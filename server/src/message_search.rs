//! Sidebar message search uses a separate WAL reader. Neither scanning history
//! nor ranking snippets should hold the engine mutex or delay an interrupt.
use crate::{Event, Id, MessageMatch, Role, Section, Server, prompt_label};
use anyhow::{Result, ensure};
use regex::Regex;
use rusqlite::{Connection, OpenFlags};
use std::{
    collections::{HashMap, HashSet},
    ops::Range,
    path::Path,
    sync::LazyLock,
};
use unicode_normalization::{UnicodeNormalization, char::is_combining_mark};

const RESULT_LIMIT: usize = 50;
const HIT_LIMIT: usize = 2_000;
const SCAN_LIMIT: i64 = 20_000;
const SNIPPET_LENGTH: usize = 240;
static READERS: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(2);

pub(crate) async fn search(server: &Server, query: String) -> Result<Event> {
    ensure!(
        query.chars().take(201).count() <= 200,
        "Search queries can contain up to 200 characters."
    );
    let Some(terms) = Terms::new(&query) else {
        return Ok(Event::MessageMatches(query, Vec::new()));
    };
    let permit = READERS.acquire().await?;
    let (root, visible, partial) = {
        let e = server.inner.lock().unwrap();
        let visible = e
            .state
            .threads
            .iter()
            .filter(|t| !t.side_chat && !t.unsent && t.section != Section::Archived)
            .map(|t| t.id)
            .collect::<HashSet<_>>();
        let partial = e.partial.values().map(|m| m.id).collect::<HashSet<_>>();
        (e.root.clone(), visible, partial)
    };
    let hits = tokio::task::spawn_blocking(move || {
        let _permit = permit;
        scan(&root, &terms, &visible, &partial)
    })
    .await??;
    Ok(Event::MessageMatches(query, hits))
}

impl MessageMatch {
    fn preference(&self) -> (u16, bool, i64) {
        (
            self.quality,
            matches!(self.role, Role::User),
            self.timestamp,
        )
    }
}

fn scan(
    root: &Path,
    terms: &Terms,
    visible: &HashSet<Id>,
    partial: &HashSet<Id>,
) -> Result<Vec<MessageMatch>> {
    let conn = Connection::open_with_flags(
        root.join("workspace.sqlite3"),
        OpenFlags::SQLITE_OPEN_READ_ONLY,
    )?;
    // Keep the scan bounded even for a very common word or a missing term.
    let mut stmt = conn.prepare(
        "SELECT id, thread, json_extract(data, '$.role'), json_extract(data, '$.timestamp'),
                json_extract(data, '$.text')
         FROM messages
         WHERE rowid > (SELECT coalesce(max(rowid),0) FROM messages) - ?1
           AND json_extract(data, '$.role') IN ('User', 'Assistant')
           AND NOT coalesce(json_extract(data, '$.agent_origin'), 0)
           AND json_extract(data, '$.html') IS NULL
         ORDER BY rowid DESC",
    )?;
    let mut rows = stmt.query([SCAN_LIMIT])?;
    let mut best = HashMap::<Id, MessageMatch>::new();
    let mut matched = 0;
    while let Some(row) = rows.next()? {
        let thread = row.get_ref(1)?.as_str()?.parse()?;
        if !visible.contains(&thread) {
            continue;
        }
        let message = row.get_ref(0)?.as_str()?.parse()?;
        if partial.contains(&message) {
            continue;
        }
        let raw = row.get_ref(4)?.as_str()?;
        let text = display_text(raw);
        let Some(Grade {
            quality,
            start,
            span,
        }) = terms.grade(&text)
        else {
            continue;
        };
        let role = if row.get_ref(2)?.as_str()? == "User" {
            Role::User
        } else {
            Role::Assistant
        };
        let Some(query) = text
            .get(span.clone())
            .filter(|s| !s.is_empty() && s.len() <= 1024)
        else {
            continue;
        };
        let mut candidate = MessageMatch {
            quality,
            hits: 1,
            timestamp: row.get(3)?,
            thread,
            message,
            role,
            query: query.to_owned(),
            excerpt: snippet(&text, start),
        };
        if let Some(old) = best.get_mut(&thread) {
            if old.quality == quality {
                old.hits += 1;
                candidate.hits = old.hits;
            }
            if candidate.preference() > old.preference() {
                *old = candidate;
            }
        } else {
            best.insert(thread, candidate);
        }
        matched += 1;
        if matched == HIT_LIMIT {
            break;
        }
    }
    let mut ordered = best.into_values().collect::<Vec<_>>();
    ordered.sort_unstable_by_key(|h| std::cmp::Reverse((h.quality, h.hits, h.timestamp, h.thread)));
    ordered.truncate(RESULT_LIMIT);
    Ok(ordered)
}

fn display_text(raw: &str) -> String {
    static WEBHOOK: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r#"(/(?:v1/hooks/[0-9a-f]{16}|api/hooks)/[^/\s"'\\]+/)[A-Za-z0-9_-]+"#).unwrap()
    });
    static LINK: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"!?\[([^\]\n]+)\]\([^\)\n]*\)").unwrap());
    let text = prompt_label(raw);
    let text = WEBHOOK.replace_all(&text, "${1}[withheld]");
    let text = LINK.replace_all(&text, "$1");
    text.replace("**", "")
        .replace('`', "")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn snippet(text: &str, start: usize) -> String {
    let mut from = text[..start]
        .char_indices()
        .rev()
        .nth(23)
        .map_or(0, |(i, _)| i);
    if from > 0
        && let Some(space) = text[from..start].find(' ')
    {
        from += space + 1;
    }
    let tail = &text[from..];
    let end = tail
        .char_indices()
        .nth(SNIPPET_LENGTH - 2)
        .map_or(tail.len(), |(i, _)| i);
    let mut out = String::new();
    if from > 0 {
        out.push('…');
    }
    out.push_str(&tail[..end]);
    if end < tail.len() {
        out.push('…');
    }
    out
}

// Keep a map from folded byte offsets back to the text the reader can see.
// The Find query must preserve the original case and accents.
fn fold(text: &str) -> (String, Vec<usize>) {
    if text.is_ascii() {
        return (text.to_ascii_lowercase(), Vec::new());
    }
    let mut out = String::with_capacity(text.len());
    let mut positions = Vec::new();
    for (at, ch) in text.char_indices() {
        let ch = match ch {
            '’' | '‘' => '\'',
            'ς' => 'σ',
            other => other,
        };
        if ch.is_ascii() {
            out.push(ch.to_ascii_lowercase());
            positions.push(at);
            continue;
        }
        let drop_accents = matches!(ch, 'À'..='ɏ' | 'Ḁ'..='ỿ')
            || (is_combining_mark(ch) && out.ends_with(|c: char| c.is_ascii_alphabetic()));
        if !drop_accents {
            out.extend(ch.to_lowercase());
            positions.resize(out.len(), at);
            continue;
        }
        for c in ch.to_lowercase().nfd().filter(|c| !is_combining_mark(*c)) {
            out.push(c);
            positions.resize(out.len(), at);
        }
    }
    positions.push(text.len());
    (out, positions)
}

struct Terms {
    phrase: String,
    words: Vec<String>,
    exact: bool,
}

struct Grade {
    quality: u16,
    // The excerpt should show the whole cluster of words. Find can only
    // navigate to a single continuous span within that excerpt.
    start: usize,
    span: Range<usize>,
}

fn searchable(word: &str) -> bool {
    let len = word.chars().count();
    len >= 3
        || (len == 2
            && word
                .chars()
                .any(|c| matches!(c, 'ぁ'..='ヿ' | '㐀'..='鿿' | '가'..='힣')))
}

// A sliding window over the best occurrences of each token. With repeated
// words the first occurrence may be far from the rest of the query.
fn closest(places: &[(usize, usize)], words: usize) -> Range<usize> {
    let mut counts = vec![0; words];
    let (mut covered, mut left) = (0, 0);
    let mut best = 0..usize::MAX;
    for &(end, word) in places {
        if word >= words {
            continue;
        }
        counts[word] += 1;
        if counts[word] == 1 {
            covered += 1;
        }
        while covered == words {
            let (start, first) = places[left];
            left += 1;
            if first >= words {
                continue;
            }
            if end - start < best.len() {
                best = start..end;
            }
            counts[first] -= 1;
            if counts[first] == 0 {
                covered -= 1;
            }
        }
    }
    best
}

impl Terms {
    fn new(query: &str) -> Option<Self> {
        let q = query.trim();
        let exact = q.strip_prefix('"').and_then(|q| q.strip_suffix('"'));
        let folded = fold(exact.unwrap_or(q)).0;
        let mut words = folded
            .split_whitespace()
            .map(str::to_owned)
            .collect::<Vec<_>>();
        if !words.iter().any(|w| searchable(w)) {
            return None;
        }
        let phrase = words.join(" ");
        words.sort_by_key(|w| !searchable(w));
        Some(Self {
            phrase,
            words,
            exact: exact.is_some(),
        })
    }

    fn grade(&self, text: &str) -> Option<Grade> {
        let (folded, offsets) = fold(text);
        let original = |i: usize| offsets.get(i).copied().unwrap_or(i);
        let position = |span: Range<usize>| original(span.start)..original(span.end);
        let mut quality = 100;
        let mut places = Vec::new();
        let mut long = 0;
        for (index, word) in self.words.iter().enumerate() {
            let mut best = 0;
            let previous = places.len();
            let needs_start = word.chars().count() < 4;
            for (at, _) in folded.match_indices(word) {
                let end = at + word.len();
                let prefix = !folded[..at].ends_with(char::is_alphanumeric);
                let score = if !prefix {
                    if needs_start {
                        continue;
                    }
                    30
                } else if folded[end..].starts_with(char::is_alphanumeric) {
                    80
                } else {
                    100
                };
                if score > best {
                    places.truncate(previous);
                    best = score;
                }
                if score == best && (self.words.len() > 1 || places.is_empty()) {
                    places.push((at, index));
                }
                if score == 100 && self.words.len() == 1 {
                    break;
                }
            }
            if best == 0 {
                return None;
            }
            if searchable(word) {
                long += 1;
                quality = quality.min(best);
            }
        }
        if self.words.len() > 1
            && let Some((at, _)) = folded.match_indices(&self.phrase).find(|(at, _)| {
                !folded[..*at].ends_with(char::is_alphanumeric)
                    && !folded[*at + self.phrase.len()..].starts_with(char::is_alphanumeric)
            })
        {
            return Some(Grade {
                quality: quality + 25,
                start: original(at),
                span: position(at..at + self.phrase.len()),
            });
        }
        if self.exact && (self.words.len() > 1 || quality < 100) {
            return None;
        }
        places.sort_unstable();
        let mut cluster = closest(&places, self.words.len());
        let near = folded[cluster.clone()].chars().take(61).count() <= 60;
        if !near && long < self.words.len() {
            cluster = closest(&places, long);
        }
        // Prefer the longest word, breaking ties in the order typed.
        let mut longest = 0..0;
        let mut length = 0;
        for (index, word) in self.words[..long].iter().enumerate() {
            let chars = word.chars().count();
            if chars > length
                && let Some(&(at, _)) = places
                    .iter()
                    .find(|&&(at, i)| i == index && at >= cluster.start && at <= cluster.end)
            {
                longest = at..at + word.len();
                length = chars;
            }
        }
        Some(Grade {
            quality: quality + if long > 1 && near { 10 } else { 0 },
            start: original(cluster.start),
            span: position(longest),
        })
    }
}

impl MessageMatch {
    /// Sidebar highlights include each searchable word, even when Find
    /// navigates to only one of them. Byte ranges refer to the original text.
    pub fn snippet_ranges(&self, query: &str) -> Vec<Range<usize>> {
        let Some(terms) = Terms::new(query) else {
            return vec![];
        };
        let (text, offsets) = fold(&self.excerpt);
        let original = |i: usize| offsets.get(i).copied().unwrap_or(i);
        let mut ranges = Vec::new();
        let words = if terms.exact {
            std::slice::from_ref(&terms.phrase)
        } else {
            terms.words.as_slice()
        };
        for word in words.iter().take_while(|w| searchable(w)) {
            let needs_start = terms.exact || word.chars().count() < 4;
            for (at, _) in text.match_indices(word) {
                let end = at + word.len();
                if (needs_start && text[..at].ends_with(char::is_alphanumeric))
                    || (terms.exact && text[end..].starts_with(char::is_alphanumeric))
                {
                    continue;
                }
                ranges.push(original(at)..original(end));
            }
        }
        ranges.sort_unstable_by_key(|r| r.start);
        ranges.dedup_by(|next, prev| {
            if next.start >= prev.end {
                return false;
            }
            prev.end = prev.end.max(next.end);
            true
        });
        ranges
    }
}
