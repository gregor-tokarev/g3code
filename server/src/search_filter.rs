//! Parse paths on either side of the connection with the same query syntax.
//! File search ranks the approved list locally. Content search applies its
//! constraints on the host before opening files.
use fff_query_parser::{Constraint, FileSearchConfig, GrepConfig, ParserConfig, QueryParser};
use globset::{GlobBuilder, GlobMatcher};

pub const MAX_QUERY: usize = 256;

#[derive(Default)]
pub struct Filters {
    extensions: Vec<String>,
    patterns: Vec<(GlobMatcher, bool)>,
    segments: Vec<(String, bool)>,
    types: Vec<(ignore::types::Types, bool)>,
}

struct Names;
impl ParserConfig for Names {
    fn enable_location(&self) -> bool {
        false
    }
    fn enable_git_status(&self) -> bool {
        false
    }
    fn is_glob_pattern(&self, token: &str) -> bool {
        token != "*" && FileSearchConfig.is_glob_pattern(token)
    }
}

impl Filters {
    pub fn files(query: &str) -> (String, Self) {
        Self::parse(Names, query, false)
    }

    pub(crate) fn contents(query: &str, _regex: bool) -> (String, Self) {
        Self::parse(GrepConfig, query, true)
    }

    fn parse(config: impl ParserConfig, raw: &str, contents: bool) -> (String, Self) {
        let query = QueryParser::new(config).parse(raw);
        let mut filters = Self::default();
        if contents && query.constraints.is_empty() {
            // Leading, trailing, and repeated spaces are significant in unfiltered content searches.
            return (raw.to_string(), filters);
        }
        let mut text = query.grep_text();
        if contents && text.is_empty() {
            return (raw.trim().into(), filters);
        }
        for constraint in query.constraints {
            let (filter, exclude) = match constraint {
                Constraint::Not(inner) => (*inner, true),
                other => (other, false),
            };
            match filter {
                Constraint::Extension(ext) if !exclude => {
                    filters.extensions.push(format!(".{}", ext.to_lowercase()))
                }
                Constraint::Extension(ext) => filters.glob(&format!("*.{ext}"), true),
                Constraint::Glob(pattern) => filters.glob(pattern, exclude),
                Constraint::PathSegment(dir) => filters
                    .segments
                    .push((format!("/{}/", dir.to_lowercase()), exclude)),
                Constraint::Text(word) => filters.segments.push((word.to_lowercase(), exclude)),
                Constraint::FileType(kind) => {
                    if let Ok(set) = ignore::types::TypesBuilder::new()
                        .add_defaults()
                        .select(kind)
                        .build()
                    {
                        filters.types.push((set, exclude));
                    } else {
                        if !text.is_empty() {
                            text.push(' ');
                        }
                        if exclude {
                            text.push('!');
                        }
                        text.push_str("type:");
                        text.push_str(kind);
                    }
                }
                _ => {}
            }
        }
        (text, filters)
    }

    fn glob(&mut self, pattern: &str, exclude: bool) {
        if let Ok(glob) = GlobBuilder::new(pattern)
            .case_insensitive(true)
            .literal_separator(false)
            .build()
        {
            self.patterns.push((glob.compile_matcher(), exclude));
        }
    }

    pub fn accepts(&self, path: &str) -> bool {
        if self
            .patterns
            .iter()
            .any(|(glob, exclude)| glob.is_match(path) == *exclude)
            || self
                .types
                .iter()
                .any(|(kind, exclude)| kind.matched(path, false).is_whitelist() == *exclude)
        {
            return false;
        }
        if self.extensions.is_empty() && self.segments.is_empty() {
            return true;
        }
        let path = format!("/{}", path.to_lowercase());
        (self.extensions.is_empty() || self.extensions.iter().any(|ext| path.ends_with(ext)))
            && self
                .segments
                .iter()
                .all(|(part, exclude)| path.contains(part) != *exclude)
    }
}
