//! Retain the byte range of the actual trigger, including multibyte currency
//! symbols and prompts that use full-width punctuation in place of spaces.
use regex::Regex;
use std::sync::LazyLock;

static CURRENCY: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\p{Sc}").unwrap());
static AMOUNT: LazyLock<Regex> = LazyLock::new(|| {
    let number = r"[0-9][0-9,._]*(?:[kK]|[mMbBtT]n?|[eE][0-9]+)?";
    Regex::new(&format!(r#"^\.?{number}(?:[-–]\p{{Sc}}?(?:{number})?)?(?:\+[A-Za-z]*|%)?(?:/(?:[0-9]+(?:\.[0-9]+)?)?[A-Za-z]*)*[.,;:!?\p{{Pe}}*~"'«“‘‹’”»›…]*$"#)).unwrap()
});
const PUNCT: &str = r"[[　-〿＀-￯،؛؟۔]&&[\p{P}\p{S}]]";
static MARK: LazyLock<Regex> = LazyLock::new(|| Regex::new(PUNCT).unwrap());
static PULL: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(&format!(
        r"(?:^|\p{{Ps}}|{PUNCT})(#(?:[\p{{L}}\p{{N}}][\p{{L}}\p{{M}}\p{{N}}_-]*)?)$"
    ))
    .unwrap()
});
static LINE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"[^:]:[0-9]+(?:-[0-9]+)?[^a-zA-Z0-9_/\\]*$").unwrap());

pub(super) fn skill_symbols(text: &str) -> impl Iterator<Item = (usize, usize)> + '_ {
    CURRENCY.find_iter(text).map(|m| (m.start(), m.end()))
}

pub(in crate::ui) fn has_symbol(text: &str) -> bool {
    CURRENCY.is_match(text)
}

pub(super) fn boundary(c: char) -> bool {
    c.is_whitespace() || (!c.is_ascii() && MARK.is_match(c.encode_utf8(&mut [0; 4])))
}

pub(super) fn at(text: &str, cursor: usize) -> Option<(char, usize, &str)> {
    let word = text.get(..cursor)?.rsplit(char::is_whitespace).next()?;
    let start = cursor - word.len();
    let first = word.chars().next()?;
    if first == '/' {
        // A slash inside the word, even after the caret, makes this a path.
        let rest = text[start + 1..].split(char::is_whitespace).next()?;
        return (!rest.contains(['/', '\\'])).then_some(('/', start, &word[1..]));
    }
    if word.contains('#')
        && first != '@'
        && !has_symbol(&word[..first.len_utf8()])
        && let Some(pull) = PULL.captures(word).and_then(|m| m.get(1))
    {
        return Some(('#', start + pull.start(), &pull.as_str()[1..]));
    }
    // A later "，@" starts a new path, but punctuation within filenames stays
    // in the query. A skill ends at the next such mark.
    let mut path = (first == '@').then_some(0);
    let mut part = 0;
    for mark in MARK.find_iter(word) {
        if word[mark.end()..].starts_with('@') {
            path = Some(mark.end());
        }
        // Full-width dollar and yen signs are themselves skill triggers.
        if mark.start() != part || !has_symbol(mark.as_str()) {
            part = mark.end();
        }
    }
    let token = &word[part..];
    if let Some(query) = token.strip_prefix(':') {
        if query
            .chars()
            .next()
            .is_none_or(|c| c.is_alphanumeric() || matches!(c, '_' | '-'))
        {
            return Some((':', start + part, query));
        }
    } else if let Some((0, after)) = skill_symbols(token).next() {
        let query = &token[after..];
        return (!AMOUNT.is_match(query)).then_some(('$', start + part, query));
    }
    let at = path?;
    let query = &word[at + 1..];
    (!LINE.is_match(query)).then_some(('@', start + at, query))
}
