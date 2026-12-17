//! Mermaid source highlighting. Keep punctuation and label text separate
//! from node identifiers, including adjacent sequence arrows like A->>B.
use super::*;
use std::ops::Range;

pub(super) fn colorize(text: &str, apply: impl FnMut(Range<usize>, &'static str)) {
    tokens(text, false, apply);
}

pub(super) fn colorize_excerpt(text: &str, apply: impl FnMut(Range<usize>, &'static str)) {
    tokens(text, true, apply);
}

fn tokens(text: &str, excerpt: bool, mut apply: impl FnMut(Range<usize>, &'static str)) {
    static TOKENS: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
            r#"%%[^\n]*|"(?:[^"\\]|\\.)*"|(?:<+|o|x)?(?:-+|=+|-\.+-)(?:>+|o|x|\)|\])?|[\p{L}_][\w]*|\d+(?:\.\d+)?|[^\s]"#
        ).unwrap()
    });
    let mut first = true;
    let mut offset = 0;
    let mut sequence = excerpt && (text.contains("->>") || text.contains("-->>"));
    for line in text.split_inclusive('\n') {
        let mut label = false;
        let mut brackets = 0usize;
        for token in TOKENS.find_iter(line) {
            let word = token.as_str();
            let span = offset + token.start()..offset + token.end();
            let scope = if word.starts_with("%%") {
                "comment"
            } else if word.starts_with('"') || label {
                first = false;
                "string"
            } else if first {
                sequence |= word == "sequenceDiagram";
                first = false;
                "keyword"
            } else if word.starts_with(['-', '=', '<'])
                || word.starts_with("o-")
                || word.starts_with("x-")
            {
                "operator"
            } else {
                match word {
                    "title" | "accTitle" | "accDescr" => {
                        label = true;
                        "keyword"
                    }
                    "as" | "participant" | "actor" | "end" | "subgraph" | "direction" | "note"
                    | "activate" | "deactivate" | "rect" | "loop" | "alt" | "else" | "opt"
                    | "par" | "and" | "critical" | "break" | "autonumber" | "classDef"
                    | "class" | "style" | "linkStyle" | "section" | "dateFormat" | "axisFormat"
                    | "classDiagram" | "state" | "showData" => "keyword",
                    "LR" | "RL" | "BT" | "TB" | "TD" => "constant",
                    ":" => {
                        label = sequence;
                        "punctuation"
                    }
                    "[" | "(" | "{" => {
                        brackets += 1;
                        "punctuation"
                    }
                    "]" | ")" | "}" => {
                        brackets = brackets.saturating_sub(1);
                        "punctuation"
                    }
                    "|" => {
                        brackets = usize::from(brackets == 0);
                        "punctuation"
                    }
                    _ if brackets > 0 => "string",
                    _ if word.starts_with(|c: char| c.is_ascii_digit()) => "number",
                    _ if word.starts_with(|c: char| c.is_alphabetic() || c == '_') => "variable",
                    "." => "operator",
                    _ => "punctuation",
                }
            };
            apply(span, scope);
        }
        offset += line.len();
    }
}
