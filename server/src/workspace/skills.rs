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
    user_invocable: Option<bool>,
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

fn prefix(path: &Path, root: &Path) -> Option<(PathBuf, String)> {
    let path = path.canonicalize().ok()?;
    if !path.starts_with(root) || !path.is_file() {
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
        let header = text
            .strip_prefix("---\n")
            .and_then(|s| s.split_once("\n---"))
            .and_then(|(yaml, _)| serde_saphyr::from_str::<Header>(yaml).ok())
            .unwrap_or_default();
        if header.user_invocable == Some(false) {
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

fn catalog(cwd: &Path) -> Vec<SkillInfo> {
    let mut skills = BTreeMap::new();
    let roots = [".agents/skills", ".claude/skills", ".codex/skills"];
    for folder in roots {
        discover(&cwd.join(folder), cwd, "Repo", &mut skills);
    }
    if let Some(home) = dirs::home_dir().and_then(|d| d.canonicalize().ok()) {
        for folder in roots {
            discover(&home.join(folder), &home, "Personal", &mut skills);
        }
        let codex = std::env::var_os("CODEX_HOME")
            .map(std::path::PathBuf::from)
            .unwrap_or_else(|| home.join(".codex"));
        if let Ok(codex) = codex.canonicalize() {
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

fn instruction_roots(runtime: Option<&crate::provider::Runtime>) -> Vec<PathBuf> {
    let home = dirs::home_dir();
    let codex = runtime
        .and_then(|r| r.env.get("CODEX_HOME").map(PathBuf::from))
        .or_else(|| std::env::var_os("CODEX_HOME").map(PathBuf::from))
        .or_else(|| home.as_ref().map(|h| h.join(".codex")));
    home.into_iter()
        .flat_map(|h| {
            [
                h.join(".agents/skills"),
                h.join(".claude/skills"),
                h.join(".codex/skills"),
            ]
        })
        .chain(
            codex
                .into_iter()
                .flat_map(|h| [h.join("skills"), h.join("plugins/cache")]),
        )
        .filter_map(|path| path.canonicalize().ok())
        .collect()
}

pub(crate) fn result(
    cwd: &Path,
    action: &crate::WorkspaceAction,
    discovery: Option<(crate::provider::Runtime, Vec<String>)>,
) -> anyhow::Result<crate::WorkspaceResult> {
    use crate::{WorkspaceAction as A, WorkspaceResult as R};
    use anyhow::{Context, ensure};

    let requested = match action {
        A::ProviderSkills { instructions, .. } => instructions.as_deref(),
        _ => None,
    };
    let provider = discovery.as_ref().and_then(|(runtime, extra)| {
        tokio::runtime::Handle::current()
            .block_on(crate::provider::codex_skills(runtime, extra, cwd))
    });
    let mut skills = provider.unwrap_or_else(|| catalog(cwd));
    let roots = if matches!(action, A::ProviderSkills { .. }) {
        instruction_roots(discovery.as_ref().map(|(runtime, _)| runtime))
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
