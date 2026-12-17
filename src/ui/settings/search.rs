//! Shared settings search for the command palette and the Settings sidebar.
//! The English labels and search terms in search.tsv follow T3 Code 0.1.15
//! (MIT). Each row is a page, a title, then separate optional alias fields.
//! Source order breaks ties. Only index destinations implemented by this client.
use super::*;
use std::sync::LazyLock;
use unicode_normalization::{UnicodeNormalization, char::is_combining_mark};

const TABS: &[(&str, &str)] = &[
    ("settings-2", "General"),
    ("palette", "Appearance"),
    ("message-square-text", "Chat"),
    ("file-diff", "Diffs & pull requests"),
    ("keyboard", "Keybindings"),
    ("bot", "Providers"),
    ("plug", "Tools"),
    ("messages-square", "Threads"),
    ("globe", "Browser"),
    ("smartphone", "Devices"),
    ("calendar-clock", "Scheduled tasks"),
    ("panels-top-left", "Projects"),
    ("git-branch", "Source control & issues"),
    ("folder-tree", "Worktrees"),
    ("server", "Environments"),
    ("shield-check", "Sharing & access"),
    ("wrench", "Maintenance"),
    ("flask-conical", "Labs"),
    ("info", "About"),
    ("archive", "Archive"),
];

type Destination = (&'static str, &'static str, &'static str);

struct Entry {
    destination: Destination,
    title: String,
    title_words: Option<String>,
    fields: Vec<String>,
    shortcut: bool,
}

pub(in crate::ui) fn normalized(text: &str) -> String {
    text.nfkd()
        .filter(|c| !is_combining_mark(*c))
        .flat_map(char::to_lowercase)
        .map(|c| if c == 'ς' { 'σ' } else { c })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

// The palette scores word starts. Keep both "GitCafe" and "Git Cafe"
// searchable before case folding erases the boundary.
fn split_capitals(text: &str) -> Option<String> {
    let mut expanded = String::new();
    let mut from = 0;
    let mut lower = false;
    for (at, c) in text.char_indices() {
        if lower && c.is_uppercase() {
            expanded.push_str(&text[from..at]);
            expanded.push(' ');
            from = at;
        }
        lower = c.is_lowercase();
    }
    if from == 0 {
        return None;
    }
    expanded.push_str(&text[from..]);
    Some(normalized(&expanded))
}

impl Entry {
    fn new(
        page: &'static str,
        title: &'static str,
        aliases: impl Iterator<Item = &'static str>,
        shortcut: bool,
    ) -> Self {
        let &(icon, _) = TABS
            .iter()
            .find(|(_, name)| *name == page)
            .expect("unknown settings page");
        Self {
            destination: (icon, page, title),
            title: normalized(title),
            title_words: split_capitals(title),
            fields: std::iter::once(page)
                .chain(aliases)
                .flat_map(|field| std::iter::once(normalized(field)).chain(split_capitals(field)))
                .collect(),
            shortcut,
        }
    }

    fn palette_score(&self, query: &menus::PaletteQuery<'_>, typos: bool) -> Option<u16> {
        query.score(&self.title, &self.fields, typos).max(
            self.title_words
                .as_ref()
                .and_then(|words| query.score(words, &self.fields, typos)),
        )
    }

    fn rank(&self, query: &str, tokens: &[&str]) -> Option<u8> {
        if self.title == query {
            Some(0)
        } else if self.title.starts_with(query) {
            Some(1)
        } else if self.title.contains(query) {
            Some(2)
        } else if tokens.iter().all(|word| self.title.contains(word)) {
            Some(3)
        } else if self.fields.iter().any(|field| field.contains(query)) {
            Some(4)
        } else if tokens.iter().all(|word| {
            self.title.contains(word) || self.fields.iter().any(|field| field.contains(word))
        }) {
            Some(5)
        } else {
            None
        }
    }
}

static INDEX: LazyLock<Vec<Entry>> = LazyLock::new(|| {
    let mut shortcuts = shortcuts::COMMANDS
        .iter()
        .map(|&(id, label, binding)| {
            Entry::new(
                "Keybindings",
                shortcuts::binding_label(id, label),
                [shortcuts::external_command(id), binding].into_iter(),
                true,
            )
        })
        .collect::<Vec<_>>();
    shortcuts.sort_by(|a, b| a.title.cmp(&b.title));
    include_str!("search.tsv")
        .lines()
        .map(|line| {
            let mut fields = line.split('\t');
            let page = fields.next().expect("missing settings page");
            let title = fields.next().expect("missing settings title");
            Entry::new(page, title, fields, false)
        })
        .chain(shortcuts)
        .collect()
});

impl Workspace {
    fn search_entries(&self) -> impl Iterator<Item = &'static Entry> {
        let gateway = self.gateway_enabled();
        INDEX.iter().filter(move |entry| {
            let (_, page, title) = entry.destination;
            match (page, title) {
                ("Tools", _) => gateway,
                ("Environments", "Linked environments") => self.links_on(),
                (
                    "Sharing & access",
                    "Network access" | "Tailscale HTTPS" | "MCP URL" | "T3 Connect",
                ) => !self.client.remote,
                ("Appearance", "Font smoothing") => cfg!(target_os = "macos"),
                _ => true,
            }
        })
    }

    // Keep English terms as aliases. A translated result still navigates by
    // its original destination, including a deep link to an individual row.
    fn translated_entry(&self, entry: &Entry) -> Option<Entry> {
        let (_, page, title) = entry.destination;
        let shown = self.localized(title);
        let section = self.localized(page);
        if shown == title && section == page {
            return None;
        }
        Some(Entry {
            destination: entry.destination,
            title: normalized(shown),
            title_words: split_capitals(shown),
            fields: vec![normalized(section)],
            shortcut: entry.shortcut,
        })
    }

    pub(in crate::ui) fn palette_settings(
        &self,
        query: &menus::PaletteQuery<'_>,
        typos: bool,
    ) -> Vec<(u16, &'static str, &'static str)> {
        self.search_entries()
            .filter_map(|entry| {
                let (_, page, title) = entry.destination;
                let score = entry
                    .palette_score(query, typos)
                    .or_else(|| self.translated_entry(entry)?.palette_score(query, typos))?;
                Some((if entry.shortcut { score / 10 } else { score }, page, title))
            })
            .collect()
    }

    pub(in crate::ui) fn settings_matches(&self, search: &str) -> Vec<Destination> {
        let query = normalized(search);
        let gateway = self.gateway_enabled();
        if search.trim().is_empty() {
            return TABS
                .iter()
                .filter(|(_, name)| *name != "Tools" || gateway)
                .map(|&(glyph, page)| (glyph, page, page))
                .collect();
        }
        if query.is_empty() {
            return vec![];
        }
        let tokens = query.split(' ').collect::<Vec<_>>();
        let mut results = self
            .search_entries()
            .filter_map(|entry| {
                Some((
                    entry.shortcut,
                    entry
                        .rank(&query, &tokens)
                        .or_else(|| self.translated_entry(entry)?.rank(&query, &tokens))?,
                    entry.destination,
                ))
            })
            .collect::<Vec<_>>();
        results.sort_by_key(|&(secondary, rank, _)| (secondary, rank));
        results.into_iter().map(|(_, _, item)| item).collect()
    }
}
