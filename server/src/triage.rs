//! The desktop and the standalone CLI use the same offline instructions.
//! No logs, paths, account data or environment variables are collected here.
pub const PLAYBOOK: &str = "triage-playbook.md";

// Reserve a custom UUID version for generated playbooks. An ordinary file
// uploaded under the same name must never get replaced during a host switch.
pub(crate) fn attachment() -> crate::StagedFile {
    let id = uuid::Builder::from_custom_bytes(*crate::Id::new_v4().as_bytes()).into_uuid();
    crate::StagedFile {
        id,
        name: PLAYBOOK.into(),
    }
}

pub fn is_playbook(path: &std::path::Path) -> bool {
    crate::StagedFile::from_path(path)
        .is_some_and(|file| file.name == PLAYBOOK && file.id.get_version_num() == 8)
}

pub fn playbook() -> String {
    format!(
        "# G3 Code triage playbook\n\nG3 Code v{} on {} ({}).\n\n{}",
        env!("CARGO_PKG_VERSION"),
        std::env::consts::OS,
        std::env::consts::ARCH,
        include_str!("triage.md")
    )
}
