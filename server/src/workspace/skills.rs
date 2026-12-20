//! Discovery returns metadata only. View instructions rechecks the live
//! provider catalog before reading a single, explicitly opened SKILL.md.
use crate::SkillInfo;
use serde::Deserialize;
use std::{
    collections::BTreeMap,
    fs,
    io::Read,
    path::{Path, PathBuf},
};

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "kebab-case")]
struct Header {
    name: String,
    description: String,
    user_invocable: Option<serde_json::Value>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Metadata {
    interface: Interface,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Interface {
    display_name: String,
    short_description: String,
}

pub(crate) struct Discovery {
    pub driver: String,
    pub installed: bool,
    pub runtime: Option<crate::provider::Runtime>,
    pub extra: Vec<String>,
}

fn is_not_user_invocable(value: Option<&serde_json::Value>) -> bool {
    match value {
        Some(serde_json::Value::Bool(false)) => true,
        Some(serde_json::Value::Number(n)) => n.as_i64() == Some(0),
        Some(serde_json::Value::String(s)) => {
            matches!(s.trim().to_ascii_lowercase().as_str(), "false" | "no" | "off" | "n")
        }
        _ => false,
    }
}

fn parse_header(text: &str) -> Result<Header, ()> {
    if let Some(rest) = text.strip_prefix("---\n")
        && let Some((yaml, _)) = rest.split_once("\n---")
    {
        serde_saphyr::from_str::<Header>(yaml).map_err(|_| ())
    } else {
        Ok(Header::default())
    }
}

fn prefix_any(path: &Path, roots: &[&Path]) -> Option<(PathBuf, String)> {
    let path = path.canonicalize().ok()?;
    if !roots.iter().any(|root| path.starts_with(root)) || !path.is_file() {
        return None;
    }
    let mut bytes = Vec::new();
    fs::File::open(&path)
        .ok()?
        .take(16 * 1024)
        .read_to_end(&mut bytes)
        .ok()?;
    Some((path, String::from_utf8_lossy(&bytes).replace("\r\n", "\n")))
}

fn prefix(path: &Path, root: &Path) -> Option<(PathBuf, String)> {
    prefix_any(path, &[root])
}

fn discover(folder: &Path, root: &Path, source: &str, skills: &mut BTreeMap<String, SkillInfo>) {
    let Ok(entries) = fs::read_dir(folder) else {
        return;
    };
    for entry in entries.flatten().take(512) {
        if skills.len() >= 512 {
            break;
        }
        let path = entry.path();
        let Some((file, text)) = prefix(&path.join("SKILL.md"), root) else {
            continue;
        };
        let header = parse_header(&text).unwrap_or_default();
        if is_not_user_invocable(header.user_invocable.as_ref()) {
            continue;
        }
        let name = if header.name.trim().is_empty() {
            entry.file_name().to_string_lossy().into_owned()
        } else {
            header.name.trim().to_owned()
        };
        if name.starts_with('.') || name.len() > 128 || name.contains(char::is_control) {
            continue;
        }
        let display = prefix(&path.join("agents/openai.yaml"), root)
            .and_then(|(_, s)| serde_saphyr::from_str::<Metadata>(&s).ok())
            .unwrap_or_default()
            .interface;
        let label = if display.display_name.trim().is_empty() {
            name.clone()
        } else {
            display.display_name.trim().chars().take(128).collect()
        };
        let details = header
            .description
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .chars()
            .take(2048)
            .collect::<String>();
        let description = if display.short_description.trim().is_empty() {
            details.chars().take(400).collect()
        } else {
            display
                .short_description
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ")
                .chars()
                .take(400)
                .collect()
        };
        let instructions = if source == "Repo" {
            file.strip_prefix(root).ok().map(Path::to_owned)
        } else {
            Some(file)
        }
        .filter(|p| p.to_str().is_some());
        skills.entry(name.to_lowercase()).or_insert(SkillInfo {
            name,
            label,
            details: if details == description {
                String::new()
            } else {
                details
            },
            description,
            instructions,
            source: source.into(),
        });
    }
}

fn resolve_claude_config_dir(
    cwd: &Path,
    runtime: Option<&crate::provider::Runtime>,
) -> Option<PathBuf> {
    let configured = runtime
        .and_then(|r| r.env.get("CLAUDE_CONFIG_DIR"))
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
        .or_else(|| {
            std::env::var_os("CLAUDE_CONFIG_DIR")
                .map(PathBuf::from)
                .filter(|p| !p.as_os_str().is_empty())
        });
    if let Some(dir) = configured {
        return Some(if dir.is_absolute() {
            dir
        } else {
            cwd.join(dir)
        });
    }
    dirs::home_dir().map(|h| h.join(".claude"))
}

fn resolve_codex_home(runtime: Option<&crate::provider::Runtime>) -> Option<PathBuf> {
    runtime
        .and_then(|r| r.env.get("CODEX_HOME"))
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
        .or_else(|| {
            std::env::var_os("CODEX_HOME")
                .map(PathBuf::from)
                .filter(|p| !p.as_os_str().is_empty())
        })
        .or_else(|| dirs::home_dir().map(|h| h.join(".codex")))
}

fn resolve_pi_home(runtime: Option<&crate::provider::Runtime>) -> Option<PathBuf> {
    runtime
        .and_then(|r| r.env.get("PI_CODING_AGENT_DIR"))
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
        .or_else(|| {
            std::env::var_os("PI_CODING_AGENT_DIR")
                .map(PathBuf::from)
                .filter(|p| !p.as_os_str().is_empty())
        })
        .or_else(|| dirs::home_dir().map(|h| h.join(".pi/agent")))
}

fn read_claude_skill_overrides(config_dir: &Path, cwd: &Path) -> BTreeMap<String, bool> {
    let mut paths = vec![
        config_dir.join("settings.json"),
        cwd.join(".claude/settings.json"),
        cwd.join(".claude/settings.local.json"),
    ];
    if let Some(repo_root) = cwd
        .ancestors()
        .find(|dir| dir.join(".git").symlink_metadata().is_ok())
        && repo_root != cwd
    {
        paths.push(repo_root.join(".claude/settings.local.json"));
    }
    #[cfg(target_os = "macos")]
    paths.push(PathBuf::from(
        "/Library/Application Support/ClaudeCode/managed-settings.json",
    ));
    #[cfg(all(unix, not(target_os = "macos")))]
    paths.push(PathBuf::from("/etc/claude-code/managed-settings.json"));
    #[cfg(windows)]
    if let Some(program_data) = std::env::var_os("PROGRAMDATA") {
        paths.push(PathBuf::from(program_data).join("ClaudeCode/managed-settings.json"));
    }

    let mut overrides = BTreeMap::new();
    for path in paths {
        let Ok(raw) = fs::read_to_string(&path) else {
            continue;
        };
        let Ok(json) = serde_json::from_str::<serde_json::Value>(&raw) else {
            continue;
        };
        let Some(map) = json.get("skillOverrides").and_then(|v| v.as_object()) else {
            continue;
        };
        let valid = map.values().all(|v| {
            matches!(
                v.as_str(),
                Some("on" | "name-only" | "user-invocable-only" | "off")
            )
        });
        if !valid {
            continue;
        }
        for (name, value) in map {
            overrides.insert(name.clone(), value.as_str() != Some("off"));
        }
    }
    overrides
}

/// Match Claude Code skill discovery (`ClaudeSkills.ts`): scan only
/// `$CLAUDE_CONFIG_DIR/skills` (user) and `<cwd>/.claude/skills` (project),
/// honoring `skillOverrides` and `user-invocable: false`, and never leaking
/// Codex system or plugin skills.
fn claude_catalog(cwd: &Path, runtime: Option<&crate::provider::Runtime>) -> Vec<SkillInfo> {
    let mut skills = BTreeMap::new();
    let config_dir = resolve_claude_config_dir(cwd, runtime);
    let overrides = config_dir
        .as_deref()
        .map(|dir| read_claude_skill_overrides(dir, cwd))
        .unwrap_or_default();

    let home = dirs::home_dir().and_then(|h| h.canonicalize().ok());
    let mut roots: Vec<(PathBuf, PathBuf, &str)> = Vec::new();
    if let Some(dir) = config_dir
        && let Ok(canonical) = dir.canonicalize()
    {
        roots.push((canonical.join("skills"), canonical, "Personal"));
    }
    roots.push((cwd.join(".claude/skills"), cwd.to_path_buf(), "Repo"));

    for (folder, root, source) in roots {
        let Ok(entries) = fs::read_dir(&folder) else {
            continue;
        };
        let mut sorted: Vec<_> = entries.flatten().take(512).collect();
        sorted.sort_unstable_by_key(|entry| entry.file_name());
        let mut allowed_roots = vec![root.as_path()];
        if source == "Personal"
            && let Some(ref home) = home
        {
            allowed_roots.push(home.as_path());
        }
        for entry in sorted {
            if skills.len() >= 512 {
                break;
            }
            let path = entry.path();
            let Some((file, text)) = prefix_any(&path.join("SKILL.md"), &allowed_roots) else {
                continue;
            };
            let Ok(header) = parse_header(&text) else {
                continue;
            };
            if is_not_user_invocable(header.user_invocable.as_ref()) {
                continue;
            }
            let name = entry.file_name().to_string_lossy().trim().to_owned();
            if name.is_empty()
                || name.starts_with('.')
                || name.len() > 128
                || name.contains(char::is_control)
            {
                continue;
            }
            if overrides.get(&name) == Some(&false) {
                continue;
            }
            let details = header
                .description
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ")
                .chars()
                .take(2048)
                .collect::<String>();
            let description: String = details.chars().take(400).collect();
            let instructions = if source == "Repo" {
                file.strip_prefix(cwd).ok().map(Path::to_owned)
            } else {
                Some(file)
            }
            .filter(|p| p.to_str().is_some());
            skills.entry(name.to_lowercase()).or_insert(SkillInfo {
                label: name.clone(),
                name,
                details: if details == description {
                    String::new()
                } else {
                    details
                },
                description,
                instructions,
                source: source.into(),
            });
        }
    }

    let mut result = skills.into_values().collect::<Vec<_>>();
    result.sort_by_key(|s| match s.source.as_str() {
        "Repo" => 0,
        "Personal" => 1,
        _ => 2,
    });
    result
}

fn codex_catalog(cwd: &Path, runtime: Option<&crate::provider::Runtime>) -> Vec<SkillInfo> {
    let mut skills = BTreeMap::new();
    let roots = [".agents/skills", ".claude/skills", ".codex/skills"];
    for folder in roots {
        discover(&cwd.join(folder), cwd, "Repo", &mut skills);
    }
    if let Some(home) = dirs::home_dir().and_then(|d| d.canonicalize().ok()) {
        for folder in roots {
            discover(&home.join(folder), &home, "Personal", &mut skills);
        }
    }
    if let Some(codex) = resolve_codex_home(runtime).and_then(|d| d.canonicalize().ok()) {
        discover(&codex.join("skills/.system"), &codex, "System", &mut skills);
        for bundle in ["openai-bundled", "openai-primary-runtime"] {
            let root = codex.join("plugins/cache").join(bundle);
            let Ok(plugins) = fs::read_dir(root) else {
                continue;
            };
            for plugin in plugins.flatten().take(128) {
                let Some(version) = fs::read_dir(plugin.path())
                    .ok()
                    .and_then(|it| it.flatten().max_by_key(|entry| entry.file_name()))
                else {
                    continue;
                };
                discover(&version.path().join("skills"), &codex, "App", &mut skills);
            }
        }
    }
    let mut result = skills.into_values().collect::<Vec<_>>();
    result.sort_by_key(|s| match s.source.as_str() {
        "Repo" => 0,
        "Personal" | "App" => 1,
        "System" => 2,
        _ => 3,
    });
    result
}

fn generic_catalog(
    cwd: &Path,
    driver: &str,
    runtime: Option<&crate::provider::Runtime>,
) -> Vec<SkillInfo> {
    let mut skills = BTreeMap::new();
    discover(&cwd.join(".agents/skills"), cwd, "Repo", &mut skills);
    if driver == "Pi" {
        discover(&cwd.join(".pi/skills"), cwd, "Repo", &mut skills);
        if let Some(pi_home) = resolve_pi_home(runtime).and_then(|d| d.canonicalize().ok()) {
            discover(&pi_home.join("skills"), &pi_home, "Personal", &mut skills);
        }
    }
    if let Some(home) = dirs::home_dir().and_then(|d| d.canonicalize().ok()) {
        discover(&home.join(".agents/skills"), &home, "Personal", &mut skills);
    }
    let mut result = skills.into_values().collect::<Vec<_>>();
    result.sort_by_key(|s| match s.source.as_str() {
        "Repo" => 0,
        "Personal" => 1,
        _ => 2,
    });
    result
}

fn instruction_roots(cwd: &Path, discovery: Option<&Discovery>) -> Vec<PathBuf> {
    let home = dirs::home_dir();
    let driver = discovery.map(|d| d.driver.as_str()).unwrap_or_default();
    let runtime = discovery.and_then(|d| d.runtime.as_ref());
    let mut roots = Vec::new();
    match driver {
        "Claude" => {
            if let Some(claude) = resolve_claude_config_dir(cwd, runtime) {
                roots.push(claude.join("skills"));
            }
            if let Some(ref h) = home {
                roots.push(h.join(".agents/skills"));
            }
        }
        "Codex" => {
            if let Some(ref h) = home {
                roots.push(h.join(".agents/skills"));
                roots.push(h.join(".claude/skills"));
                roots.push(h.join(".codex/skills"));
            }
            if let Some(codex) = resolve_codex_home(runtime) {
                roots.push(codex.join("skills"));
                roots.push(codex.join("plugins/cache"));
            }
        }
        "Pi" => {
            if let Some(pi_home) = resolve_pi_home(runtime) {
                roots.push(pi_home.join("skills"));
            }
            if let Some(ref h) = home {
                roots.push(h.join(".agents/skills"));
            }
        }
        _ => {
            if let Some(ref h) = home {
                roots.push(h.join(".agents/skills"));
            }
        }
    }
    roots
        .into_iter()
        .filter_map(|path| path.canonicalize().ok())
        .collect()
}

pub(crate) fn result(
    cwd: &Path,
    action: &crate::WorkspaceAction,
    discovery: Option<Discovery>,
) -> anyhow::Result<crate::WorkspaceResult> {
    use crate::{WorkspaceAction as A, WorkspaceResult as R};
    use anyhow::{Context, ensure};

    let requested = match action {
        A::ProviderSkills { instructions, .. } => instructions.as_deref(),
        _ => None,
    };
    let driver = discovery.as_ref().map(|d| d.driver.as_str()).unwrap_or("");
    let runtime = discovery.as_ref().and_then(|d| d.runtime.as_ref());
    let mut skills = match driver {
        "Codex" => {
            let live = discovery.as_ref().and_then(|d| {
                let runtime = d.runtime.as_ref().filter(|_| d.installed)?;
                tokio::runtime::Handle::current()
                    .block_on(crate::provider::codex_skills(runtime, &d.extra, cwd))
            });
            live.unwrap_or_else(|| codex_catalog(cwd, runtime))
        }
        "Claude" => claude_catalog(cwd, runtime),
        other => generic_catalog(cwd, other, runtime),
    };
    let roots = if matches!(action, A::ProviderSkills { .. }) {
        instruction_roots(cwd, discovery.as_ref())
    } else {
        Vec::new()
    };
    for skill in &mut skills {
        if let Some(path) = &skill.instructions
            && path.is_absolute()
            && (!roots.iter().any(|r| path.starts_with(r))
                || path.file_name().is_none_or(|s| s != "SKILL.md")
                || path
                    .components()
                    .any(|p| matches!(p, std::path::Component::ParentDir)))
        {
            skill.instructions = None;
        }
    }
    let Some(path) = requested else {
        return Ok(R::SkillCatalog(skills));
    };
    let error = "This instruction file is no longer available from the provider.";
    ensure!(
        skills
            .iter()
            .any(|s| s.instructions.as_deref() == Some(path)),
        error
    );
    let root = roots
        .iter()
        .find(|root| path.starts_with(root))
        .context(error)?;
    ensure!(path.canonicalize()? == path, error);
    let (actual, body, revision) = super::read(root, path.strip_prefix(root)?)?;
    ensure!(actual == path, error);
    Ok(R::File(actual, body, revision))
}
