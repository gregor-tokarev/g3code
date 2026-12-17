use regex::Regex;
use std::{ops::Range, path::Path, sync::LazyLock};
use syntect::{
    easy::ScopeRangeIterator,
    parsing::{ParseState, ScopeStack, SyntaxSet},
};

pub(super) type Spans = Vec<(Range<usize>, &'static str)>;

// Keep parser state within a code block. Each search excerpt starts its
// own parse so unrelated results never inherit comment or string scopes.
pub(super) fn spans(path: &Path, text: &str) -> Spans {
    static SYNTAXES: LazyLock<SyntaxSet> = LazyLock::new(two_face::syntax::extra_newlines);
    let Some(syntax) = path
        .extension()
        .or_else(|| path.file_name())
        .and_then(|s| s.to_str())
        .and_then(|token| SYNTAXES.find_syntax_by_token(token))
    else {
        return Vec::new();
    };
    let mut stack = ScopeStack::new();
    let mut parser = ParseState::new(syntax);
    let mut result = Vec::new();
    let mut offset = 0;
    for line in text.split_inclusive('\n') {
        let start = offset;
        offset += line.len();
        let Ok(ops) = parser.parse_line(line, &SYNTAXES) else {
            continue;
        };
        for (range, op) in ScopeRangeIterator::new(&ops, line) {
            if stack.apply(op).is_err() || range.is_empty() {
                continue;
            }
            let scope = stack.scopes.iter().rev().find_map(|scope| {
                let scope = scope.build_string();
                if scope.contains(".escape") {
                    return Some("string.escape");
                }
                if scope.starts_with("markup.raw") {
                    return Some("string");
                }
                if scope.starts_with("markup.heading") {
                    return Some("title");
                }
                if scope.starts_with("entity.name.function")
                    || scope.starts_with("support.function")
                {
                    return Some("function");
                }
                if scope.starts_with("entity.name.type") || scope.starts_with("support.type") {
                    return Some("type");
                }
                if scope.starts_with("constant.numeric") {
                    return Some("number");
                }
                if scope.starts_with("keyword.operator") {
                    return Some("operator");
                }
                if scope.starts_with("punctuation.")
                    && !scope.starts_with("punctuation.definition.")
                {
                    return Some("punctuation");
                }
                match scope.split('.').next()? {
                    "constant" => Some("constant"),
                    "string" => Some("string"),
                    "keyword" | "storage" => Some("keyword"),
                    "variable" => Some("variable"),
                    "comment" => Some("comment"),
                    _ => None,
                }
            });
            if let Some(scope) = scope {
                result.push((start + range.start..start + range.end, scope));
            }
        }
    }
    result
}

// Color macro invocations as a function and an operator. Ignore macros
// shown in a quoted string or as part of a comment.
pub(super) fn rust_macros(text: &str) -> Spans {
    static MACRO: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(concat!(
            r#"//[^\n]*|(?s:/\*.*?\*/)|"(?:\\.|[^"\\])*"|"#,
            r"([\p{XID_Start}_]\p{XID_Continue}*)(!)[ \t]*[({\[]",
        ))
        .unwrap()
    });
    let mut result = Vec::new();
    for cap in MACRO.captures_iter(text) {
        if let (Some(name), Some(bang)) = (cap.get(1), cap.get(2)) {
            result.push((name.range(), "function"));
            result.push((bang.range(), "operator"));
        }
    }
    result
}
