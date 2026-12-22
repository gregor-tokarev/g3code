use super::{GitStatus, HashSet, ProjectSearch, relative_query};
use g3_server::search_filter::Filters;
use neo_frizbee::{Config, Matcher, Scoring, SortStrategy};
use std::cmp::Reverse;

fn term_config(max_typos: usize) -> Config {
    Config {
        max_typos: Some(max_typos as u16),
        sort: SortStrategy::Unsorted,
        scoring: Scoring {
            capitalization_bonus: 0,
            matching_case_bonus: 0,
            ..Default::default()
        },
        ..Default::default()
    }
}

impl ProjectSearch {
    pub(super) fn filter_files(&mut self, raw: &str, status: &GitStatus) {
        // File globs keep their case. Treat the brackets of route names such
        // as [id].tsx as ordinary text, without breaking *.{ts,tsx}.
        let query = relative_query(raw).replace('[', "");
        self.match_files(&query, status);
        if self.visible.is_empty() && query.contains('{') {
            self.match_files(&query.replace('{', ""), status);
        }
    }

    fn match_files(&mut self, raw: &str, status: &GitStatus) {
        let query = raw
            .split_whitespace()
            .map(|word| {
                if word.contains(['*', '?'])
                    || word
                        .split_once('{')
                        .is_some_and(|(_, rest)| rest.contains(','))
                {
                    word.to_owned()
                } else {
                    word.to_lowercase()
                }
            })
            .collect::<Vec<_>>()
            .join(" ");
        let (text, filters) = Filters::files(&query);
        // fff leaves a one-byte query in host order but still highlights it.
        let terms = text
            .split_whitespace()
            .filter(|term| term.len() >= 2)
            .collect::<Vec<_>>();
        let Some(&first) = terms.first() else {
            self.visible = self
                .files
                .iter()
                .enumerate()
                .filter(|(_, p)| filters.accepts(&p.to_string_lossy()))
                .map(|(id, _)| id)
                .take(200)
                .collect();
            return;
        };
        let typos = (first.len() / 4).clamp(2, 6);
        let first_options = term_config(typos);
        let paths = self
            .files
            .iter()
            .map(|p| p.to_string_lossy())
            .collect::<Vec<_>>();
        let changed = status
            .changes
            .iter()
            .map(|c| &c.path)
            .collect::<HashSet<_>>();
        let mut matcher = Matcher::new(first, &first_options);
        let mut hits = matcher
            .match_list(&paths)
            .into_iter()
            .filter(|m| filters.accepts(&paths[m.index as usize]))
            .map(|m| (m, u32::from(m.score)))
            .collect::<Vec<_>>();
        for &term in terms.iter().skip(1) {
            let candidates = hits
                .iter()
                .map(|(m, _)| paths[m.index as usize].as_ref())
                .collect::<Vec<_>>();
            let options = term_config(typos.min(term.len()));
            hits = Matcher::new(term, &options)
                .match_list(&candidates)
                .into_iter()
                .map(|m| {
                    let (hit, total) = hits[m.index as usize];
                    (hit, total + u32::from(m.score))
                })
                .collect();
        }
        let term_count = terms.len() as u32;
        let hits = hits
            .into_iter()
            .map(|(mut hit, total)| {
                hit.score = (total / term_count).min(u32::from(u16::MAX)) as u16;
                hit
            })
            .collect::<Vec<_>>();

        // A path can score best in a directory, even when the filename
        // also matches. Only rescore those basenames for the extra bonus.
        let path_query = terms.iter().any(|t| t.contains('/'));
        let mut bonuses = vec![0; hits.len()];
        let mut fallback = Vec::new();
        for (i, hit) in hits.iter().enumerate() {
            let path = paths[hit.index as usize].as_ref();
            let file = path.rsplit('/').next().unwrap_or(path);
            let start = (hit.end_col as usize + 1).saturating_sub(first.len());
            let score = u32::from(hit.score);
            if start >= path.len() - file.len() {
                bonuses[i] = if first.eq_ignore_ascii_case(file) {
                    score / 5 * 2
                } else {
                    (score / 6).min(30)
                };
            } else {
                if matches!(
                    file,
                    "mod.rs"
                        | "lib.rs"
                        | "main.rs"
                        | "index.js"
                        | "index.jsx"
                        | "index.ts"
                        | "index.tsx"
                        | "index.mjs"
                        | "index.cjs"
                        | "index.vue"
                        | "__init__.py"
                        | "__main__.py"
                        | "main.go"
                        | "main.c"
                        | "index.php"
                        | "main.rb"
                        | "index.rb"
                ) {
                    bonuses[i] = score * 5 / 100;
                }
                if !path_query {
                    fallback.push((i, file));
                }
            }
            if path_query {
                let suffix = first
                    .bytes()
                    .rev()
                    .zip(path.bytes().rev())
                    .take_while(|(a, b)| a.eq_ignore_ascii_case(b))
                    .count();
                let percent = suffix * 100 / first.len();
                if suffix > 10 && percent >= 30 {
                    bonuses[i] += score * percent as u32 / 100;
                }
            }
        }
        if !fallback.is_empty() {
            let names = fallback.iter().map(|(_, file)| *file).collect::<Vec<_>>();
            let full = first.len() as u32 * 16;
            for m in matcher.match_list(&names) {
                let i = fallback[m.index as usize].0;
                let score = u32::from(hits[i].score);
                bonuses[i] = if m.exact {
                    score / 5 * 2
                } else {
                    (score / 6).min(30) * u32::from(m.score).min(full) / full
                };
            }
        }
        let mut ranked = hits
            .iter()
            .zip(bonuses)
            .map(|(hit, bonus)| {
                let id = hit.index as usize;
                let score = u32::from(hit.score);
                let git_bonus = if changed.contains(&self.files[id]) {
                    score * 15 / 100
                } else {
                    0
                };
                // Preserve the host's ranking for equal fuzzy scores.
                (Reverse(score + bonus + git_bonus), id)
            })
            .collect::<Vec<_>>();
        ranked.sort_unstable();
        self.visible = ranked.into_iter().take(200).map(|(_, id)| id).collect();
    }
}
