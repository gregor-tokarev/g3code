use std::{collections::HashMap, sync::LazyLock};

// Lucide as distributed with T3 Code 0.1.15. See assets/files/Lucide-LICENSE.txt.
// Each row is a name in search order. A second column gives the corresponding
// GPUI Kit name or SVG elements when the two versions have different artwork.
const CATALOG: &str = include_str!("../../../assets/project-icons.tsv");

static CHANGES: LazyLock<HashMap<&str, &str>> = LazyLock::new(|| {
    CATALOG
        .lines()
        .filter_map(|row| row.split_once('\t'))
        .collect()
});

pub(in crate::ui) fn names() -> impl Iterator<Item = &'static str> {
    CATALOG
        .lines()
        .map(|row| row.split_once('\t').map_or(row, |(name, _)| name))
}

pub(in crate::ui) fn path(name: &str) -> String {
    // Popular icons include three aliases from earlier Lucide releases.
    let name = match name {
        "code-2" => "code-xml",
        "globe-2" => "earth",
        "layers-3" => "layers",
        name => name,
    };
    match CHANGES.get(name) {
        Some(value) if value.starts_with('<') => format!("project-icons/{name}.svg"),
        Some(alias) => format!("icons/{alias}.svg"),
        None => format!("icons/{name}.svg"),
    }
}

pub(super) fn svg(name: &str) -> Option<Vec<u8>> {
    let body = CHANGES.get(name).filter(|s| s.starts_with('<'))?;
    Some(format!(r#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round">{body}</svg>"#).into_bytes())
}
