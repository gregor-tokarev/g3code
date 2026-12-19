//! Suggestions follow the desktop release's word boundaries. Keep the byte
//! range of the actual trigger, even if the first character is multibyte.
use regex::Regex;
use std::sync::LazyLock;

static CURRENCY: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\p{Sc}").unwrap());
static AMOUNT: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^\.?[0-9][0-9,._]*(?:[kKmMbBtT]|[eE][0-9]+)?[.,;:!?)]*$").unwrap()
});
static PULL: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?:^|\p{Ps})(#(?:[\p{L}\p{N}][\p{L}\p{M}\p{N}_-]*)?)$").unwrap());

pub(super) fn skill_symbols(text: &str) -> impl Iterator<Item = (usize, usize)> + '_ {
    CURRENCY.find_iter(text).map(|m| (m.start(), m.end()))
}

pub(in crate::ui) fn has_symbol(text: &str) -> bool {
    CURRENCY.is_match(text)
}

pub(super) fn at(text: &str, cursor: usize) -> Option<(char, usize, &str)> {
    let word = text.get(..cursor)?.rsplit(char::is_whitespace).next()?;
    let start = cursor - word.len();
    let first = word.chars().next()?;
    match first {
        '/' => {
            // Only trigger slash commands at column 0 of a line, never
            // mid-line in normal prose like "hello /".
            if start > 0 && text.as_bytes()[start - 1] != b'\n' {
                return None;
            }
            // Moving the caret within an absolute path must not open commands.
            let rest = text[start + 1..]
                .split(char::is_whitespace)
                .next()
                .unwrap_or_default();
            if rest.contains(['/', '\\']) {
                return None;
            }
            Some(('/', start, &word[1..]))
        }
        '@' => Some(('@', start, &word[1..])),
        c if c == '$' || !c.is_ascii() && has_symbol(&word[..c.len_utf8()]) => {
            let query = &word[c.len_utf8()..];
            (!AMOUNT.is_match(query)).then_some(('$', start, query))
        }
        _ if word.contains('#') => {
            let pull = PULL.captures(word)?.get(1)?;
            Some(('#', start + pull.start(), &pull.as_str()[1..]))
        }
        _ => None,
    }
}
