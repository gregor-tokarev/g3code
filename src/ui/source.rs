use std::{ops::Range, path::Path};

pub(super) type Spans = Vec<(Range<usize>, &'static str)>;

const S_COMMENT: &str = "comment";
const S_STRING: &str = "string";
const S_ESCAPE: &str = "string.escape";
const S_KEYWORD: &str = "keyword";
const S_TYPE: &str = "type";
const S_FUNCTION: &str = "function";
const S_NUMBER: &str = "number";
const S_CONSTANT: &str = "constant";
const S_OPERATOR: &str = "operator";
const S_PUNCTUATION: &str = "punctuation";
const S_VARIABLE: &str = "variable";
const S_TITLE: &str = "title";

#[derive(Clone, Copy, PartialEq, Eq)]
enum Lang {
    Rust,
    TypeScript,
    JavaScript,
    Python,
    Go,
    C,
    Cpp,
    Java,
    Kotlin,
    CSharp,
    Swift,
    Shell,
    PowerShell,
    Json,
    Yaml,
    Toml,
    Sql,
    Markup,
    Css,
    Scss,
    Markdown,
    Ruby,
    Elixir,
    Php,
    Lua,
    Dockerfile,
    Makefile,
    Diff,
    Zig,
    Scala,
    Haskell,
    Proto,
    Graphql,
    CMake,
    Ini,
    Dart,
    Hcl,
    Perl,
    Clojure,
    Lisp,
    Erlang,
    OCaml,
    FSharp,
    Nix,
    R,
    Solidity,
    Groovy,
    Latex,
}

impl Lang {
    fn token(self) -> &'static str {
        match self {
            Self::Rust => "rs",
            Self::TypeScript => "ts",
            Self::JavaScript => "js",
            Self::Python => "py",
            Self::Go => "go",
            Self::C => "c",
            Self::Cpp => "cpp",
            Self::Java => "java",
            Self::Kotlin => "kt",
            Self::CSharp => "cs",
            Self::Swift => "swift",
            Self::Shell => "sh",
            Self::PowerShell => "ps1",
            Self::Json => "json",
            Self::Yaml => "yaml",
            Self::Toml => "toml",
            Self::Sql => "sql",
            Self::Markup => "html",
            Self::Css => "css",
            Self::Scss => "scss",
            Self::Markdown => "md",
            Self::Ruby => "rb",
            Self::Elixir => "ex",
            Self::Php => "php",
            Self::Lua => "lua",
            Self::Dockerfile => "dockerfile",
            Self::Makefile => "makefile",
            Self::Diff => "diff",
            Self::Zig => "zig",
            Self::Scala => "scala",
            Self::Haskell => "hs",
            Self::Proto => "proto",
            Self::Graphql => "graphql",
            Self::CMake => "cmake",
            Self::Ini => "ini",
            Self::Dart => "dart",
            Self::Hcl => "tf",
            Self::Perl => "pl",
            Self::Clojure => "clj",
            Self::Lisp => "lisp",
            Self::Erlang => "erl",
            Self::OCaml => "ml",
            Self::FSharp => "fs",
            Self::Nix => "nix",
            Self::R => "r",
            Self::Solidity => "sol",
            Self::Groovy => "groovy",
            Self::Latex => "tex",
        }
    }
}

fn lower_ascii<'a>(s: &str, buf: &'a mut [u8; 32]) -> Option<&'a str> {
    if s.len() > buf.len() || !s.is_ascii() {
        return None;
    }
    for (dst, &b) in buf.iter_mut().zip(s.as_bytes()) {
        *dst = b.to_ascii_lowercase();
    }
    std::str::from_utf8(&buf[..s.len()]).ok()
}

fn detect_filename(name: &str) -> Option<Lang> {
    let mut buf = [0u8; 32];
    let lower = lower_ascii(name, &mut buf)?;
    if lower == "dockerfile"
        || lower == "containerfile"
        || lower.starts_with("dockerfile.")
        || lower.starts_with("containerfile.")
    {
        return Some(Lang::Dockerfile);
    }
    match lower {
        "makefile" | "gnumakefile" | "justfile" => Some(Lang::Makefile),
        "cmakelists.txt" => Some(Lang::CMake),
        "cargo.lock" => Some(Lang::Toml),
        "gemfile" | "rakefile" | "podfile" | "fastfile" | "vagrantfile" => Some(Lang::Ruby),
        ".bashrc" | ".zshrc" | ".profile" | ".bash_profile" | ".zprofile" => Some(Lang::Shell),
        ".env" => Some(Lang::Ini),
        _ if lower.starts_with(".env.") => Some(Lang::Ini),
        _ => None,
    }
}

fn detect_token(token: &str) -> Option<Lang> {
    let mut buf = [0u8; 32];
    let lower = lower_ascii(token.trim(), &mut buf)?;
    match lower {
        "rs" | "rust" => Some(Lang::Rust),
        "ts" | "tsx" | "mts" | "cts" | "typescript" | "typescriptreact" => Some(Lang::TypeScript),
        "js" | "jsx" | "mjs" | "cjs" | "javascript" | "javascriptreact" => Some(Lang::JavaScript),
        "py" | "pyi" | "pyw" | "python" | "python3" => Some(Lang::Python),
        "go" | "golang" => Some(Lang::Go),
        "c" | "h" => Some(Lang::C),
        "cc" | "cpp" | "cxx" | "hpp" | "hxx" | "hh" | "c++" | "m" | "mm" | "objc"
        | "objective-c" | "objective-c++" | "objcpp" => Some(Lang::Cpp),
        "java" => Some(Lang::Java),
        "kt" | "kts" | "kotlin" => Some(Lang::Kotlin),
        "cs" | "csharp" | "c#" | "c_sharp" | "c-sharp" => Some(Lang::CSharp),
        "swift" => Some(Lang::Swift),
        "sh" | "bash" | "zsh" | "fish" | "shell" | "shellscript" | "ksh" => Some(Lang::Shell),
        "ps1" | "psm1" | "psd1" | "powershell" | "pwsh" => Some(Lang::PowerShell),
        "json" | "jsonc" | "json5" | "jsonl" => Some(Lang::Json),
        "yml" | "yaml" => Some(Lang::Yaml),
        "toml" => Some(Lang::Toml),
        "sql" | "pgsql" | "sqlite" | "mysql" => Some(Lang::Sql),
        "html" | "htm" | "xml" | "svg" | "xhtml" | "vue" | "svelte" | "astro" | "plist" => {
            Some(Lang::Markup)
        }
        "css" => Some(Lang::Css),
        "scss" | "sass" | "less" => Some(Lang::Scss),
        "md" | "mdx" | "markdown" | "mdown" | "mkd" => Some(Lang::Markdown),
        "rb" | "ruby" | "gemspec" => Some(Lang::Ruby),
        "ex" | "exs" | "elixir" => Some(Lang::Elixir),
        "php" | "phtml" => Some(Lang::Php),
        "lua" => Some(Lang::Lua),
        "dockerfile" | "containerfile" | "docker" => Some(Lang::Dockerfile),
        "makefile" | "make" | "mk" => Some(Lang::Makefile),
        "diff" | "patch" => Some(Lang::Diff),
        "zig" => Some(Lang::Zig),
        "scala" | "sc" => Some(Lang::Scala),
        "hs" | "haskell" => Some(Lang::Haskell),
        "proto" | "protobuf" => Some(Lang::Proto),
        "graphql" | "gql" => Some(Lang::Graphql),
        "cmake" => Some(Lang::CMake),
        "ini" | "cfg" | "conf" | "env" | "properties" => Some(Lang::Ini),
        "dart" => Some(Lang::Dart),
        "tf" | "tfvars" | "hcl" | "terraform" | "opentofu" => Some(Lang::Hcl),
        "pl" | "pm" | "perl" | "raku" => Some(Lang::Perl),
        "clj" | "cljs" | "cljc" | "edn" | "clojure" => Some(Lang::Clojure),
        "lisp" | "lsp" | "cl" | "el" | "elisp" | "scm" | "scheme" | "rkt" | "racket" => {
            Some(Lang::Lisp)
        }
        "erl" | "hrl" | "erlang" => Some(Lang::Erlang),
        "ml" | "mli" | "ocaml" | "re" | "rei" | "reason" => Some(Lang::OCaml),
        "fs" | "fsi" | "fsx" | "fsharp" | "f#" | "f_sharp" | "f-sharp" => Some(Lang::FSharp),
        "nix" => Some(Lang::Nix),
        "r" | "rmd" => Some(Lang::R),
        "sol" | "solidity" => Some(Lang::Solidity),
        "groovy" | "gradle" | "gvy" => Some(Lang::Groovy),
        "tex" | "latex" | "sty" | "cls" | "bib" => Some(Lang::Latex),
        "bat" | "cmd" | "batch" | "nu" | "nushell" => Some(Lang::Shell),
        "glsl" | "hlsl" | "wgsl" | "metal" | "cu" | "cuh" => Some(Lang::Cpp),
        _ => None,
    }
}

fn detect_path(path: &Path) -> Option<Lang> {
    if let Some(name) = path.file_name().and_then(|s| s.to_str())
        && let Some(lang) = detect_filename(name)
    {
        return Some(lang);
    }
    path.extension()
        .and_then(|s| s.to_str())
        .and_then(detect_token)
}

pub(super) fn lang_token_for_path(path: &Path) -> Option<&'static str> {
    detect_path(path).map(Lang::token)
}

// Keep parser state within a code block. Each search excerpt starts its
// own parse so unrelated results never inherit comment or string scopes.
pub(super) fn spans(path: &Path, text: &str) -> Spans {
    let Some(lang) = detect_path(path) else {
        return Vec::new();
    };
    lex_root(lang, text)
}

pub(super) fn spans_for_token(token: &str, text: &str) -> Spans {
    let Some(lang) = detect_token(token).or_else(|| detect_filename(token)) else {
        return Vec::new();
    };
    lex_root(lang, text)
}

fn lex_root(lang: Lang, text: &str) -> Spans {
    if text.is_empty() {
        return Vec::new();
    }
    let mut out = Emitter::new(text);
    lex_lang(lang, text, &mut out, 0);
    out.spans
}

struct Emitter<'a> {
    text: &'a str,
    spans: Spans,
    base: usize,
    last_end: usize,
}

impl<'a> Emitter<'a> {
    fn new(text: &'a str) -> Self {
        Self {
            text,
            spans: Vec::with_capacity((text.len() / 8).min(4096)),
            base: 0,
            last_end: 0,
        }
    }

    #[inline]
    fn push(&mut self, start: usize, end: usize, scope: &'static str) {
        let start = self.base + start;
        let end = self.base + end;
        if start >= end
            || end > self.text.len()
            || start < self.last_end
            || !self.text.is_char_boundary(start)
            || !self.text.is_char_boundary(end)
        {
            return;
        }
        if let Some((prev, prev_scope)) = self.spans.last_mut()
            && *prev_scope == scope
            && prev.end == start
        {
            prev.end = end;
        } else {
            self.spans.push((start..end, scope));
        }
        self.last_end = end;
    }
}

fn lex_lang(lang: Lang, text: &str, out: &mut Emitter<'_>, depth: u8) {
    match lang {
        Lang::Rust => {
            lex_code(text, &SPEC_RUST, out, 0, text.len(), false, depth);
        }
        Lang::TypeScript => {
            lex_code(text, &SPEC_TS, out, 0, text.len(), false, depth);
        }
        Lang::JavaScript => {
            lex_code(text, &SPEC_JS, out, 0, text.len(), false, depth);
        }
        Lang::Python => {
            lex_code(text, &SPEC_PYTHON, out, 0, text.len(), false, depth);
        }
        Lang::Go => {
            lex_code(text, &SPEC_GO, out, 0, text.len(), false, depth);
        }
        Lang::C => {
            lex_code(text, &SPEC_C, out, 0, text.len(), false, depth);
        }
        Lang::Cpp => {
            lex_code(text, &SPEC_CPP, out, 0, text.len(), false, depth);
        }
        Lang::Java => {
            lex_code(text, &SPEC_JAVA, out, 0, text.len(), false, depth);
        }
        Lang::Kotlin => {
            lex_code(text, &SPEC_KOTLIN, out, 0, text.len(), false, depth);
        }
        Lang::CSharp => {
            lex_code(text, &SPEC_CSHARP, out, 0, text.len(), false, depth);
        }
        Lang::Swift => {
            lex_code(text, &SPEC_SWIFT, out, 0, text.len(), false, depth);
        }
        Lang::Ruby => {
            lex_code(text, &SPEC_RUBY, out, 0, text.len(), false, depth);
        }
        Lang::Elixir => {
            lex_code(text, &SPEC_ELIXIR, out, 0, text.len(), false, depth);
        }
        Lang::Php => {
            lex_code(text, &SPEC_PHP, out, 0, text.len(), false, depth);
        }
        Lang::Lua => {
            lex_code(text, &SPEC_LUA, out, 0, text.len(), false, depth);
        }
        Lang::Sql => {
            lex_code(text, &SPEC_SQL, out, 0, text.len(), false, depth);
        }
        Lang::Zig => {
            lex_code(text, &SPEC_ZIG, out, 0, text.len(), false, depth);
        }
        Lang::Scala => {
            lex_code(text, &SPEC_SCALA, out, 0, text.len(), false, depth);
        }
        Lang::Haskell => {
            lex_code(text, &SPEC_HASKELL, out, 0, text.len(), false, depth);
        }
        Lang::Proto => {
            lex_code(text, &SPEC_PROTO, out, 0, text.len(), false, depth);
        }
        Lang::Graphql => {
            lex_code(text, &SPEC_GRAPHQL, out, 0, text.len(), false, depth);
        }
        Lang::CMake => {
            lex_code(text, &SPEC_CMAKE, out, 0, text.len(), false, depth);
        }
        Lang::Dart => {
            lex_code(text, &SPEC_DART, out, 0, text.len(), false, depth);
        }
        Lang::Hcl => {
            lex_code(text, &SPEC_HCL, out, 0, text.len(), false, depth);
        }
        Lang::Perl => {
            lex_code(text, &SPEC_PERL, out, 0, text.len(), false, depth);
        }
        Lang::Clojure => {
            lex_code(text, &SPEC_CLOJURE, out, 0, text.len(), false, depth);
        }
        Lang::Lisp => {
            lex_code(text, &SPEC_LISP, out, 0, text.len(), false, depth);
        }
        Lang::Erlang => {
            lex_code(text, &SPEC_ERLANG, out, 0, text.len(), false, depth);
        }
        Lang::OCaml => {
            lex_code(text, &SPEC_OCAML, out, 0, text.len(), false, depth);
        }
        Lang::FSharp => {
            lex_code(text, &SPEC_FSHARP, out, 0, text.len(), false, depth);
        }
        Lang::Nix => {
            lex_code(text, &SPEC_NIX, out, 0, text.len(), false, depth);
        }
        Lang::R => {
            lex_code(text, &SPEC_R, out, 0, text.len(), false, depth);
        }
        Lang::Solidity => {
            lex_code(text, &SPEC_SOLIDITY, out, 0, text.len(), false, depth);
        }
        Lang::Groovy => {
            lex_code(text, &SPEC_GROOVY, out, 0, text.len(), false, depth);
        }
        Lang::Latex => {
            lex_code(text, &SPEC_LATEX, out, 0, text.len(), false, depth);
        }
        Lang::Shell => lex_shell(text, false, out),
        Lang::PowerShell => lex_shell(text, true, out),
        Lang::Json => lex_json(text, out),
        Lang::Yaml => lex_yaml(text, out),
        Lang::Toml => lex_toml(text, out),
        Lang::Markup => lex_markup(text, out),
        Lang::Css => lex_css(text, false, out),
        Lang::Scss => lex_css(text, true, out),
        Lang::Markdown => lex_markdown(text, out, depth),
        Lang::Dockerfile => lex_dockerfile(text, out),
        Lang::Makefile => lex_makefile(text, out),
        Lang::Diff => lex_diff(text, out),
        Lang::Ini => lex_ini(text, out),
    }
}

#[inline]
fn next_char_len(text: &str, i: usize) -> usize {
    let b = text.as_bytes()[i];
    if b < 0x80 {
        1
    } else {
        text[i..].chars().next().map_or(1, char::len_utf8)
    }
}

#[inline]
fn is_ident_start_byte(b: u8) -> bool {
    b.is_ascii_alphabetic() || b == b'_'
}

#[inline]
fn is_ident_continue_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

fn scan_ident(text: &str, start: usize, allow_dollar: bool) -> usize {
    let bytes = text.as_bytes();
    let len = bytes.len();
    let mut i = start;
    while i < len {
        let b = bytes[i];
        if is_ident_continue_byte(b) || (allow_dollar && b == b'$') {
            i += 1;
        } else if b >= 0x80 {
            let Some(ch) = text[i..].chars().next() else {
                break;
            };
            if ch.is_alphanumeric() || ch == '_' {
                i += ch.len_utf8();
            } else {
                break;
            }
        } else {
            break;
        }
    }
    i
}

#[inline]
fn find_line_end(bytes: &[u8], mut i: usize) -> usize {
    while i < bytes.len() && bytes[i] != b'\n' {
        i += 1;
    }
    i
}

#[inline]
fn scan_escape(text: &str, i: usize) -> usize {
    let bytes = text.as_bytes();
    let len = bytes.len();
    if i + 1 >= len {
        return len;
    }
    match bytes[i + 1] {
        b'x' => {
            let mut end = i + 2;
            for _ in 0..2 {
                if end < len && bytes[end].is_ascii_hexdigit() {
                    end += 1;
                }
            }
            end
        }
        b'u' => {
            let mut end = i + 2;
            if end < len && bytes[end] == b'{' {
                end += 1;
                while end < len && bytes[end].is_ascii_hexdigit() {
                    end += 1;
                }
                if end < len && bytes[end] == b'}' {
                    end += 1;
                }
            } else {
                for _ in 0..4 {
                    if end < len && bytes[end].is_ascii_hexdigit() {
                        end += 1;
                    }
                }
            }
            end
        }
        b'U' => {
            let mut end = i + 2;
            for _ in 0..8 {
                if end < len && bytes[end].is_ascii_hexdigit() {
                    end += 1;
                }
            }
            end
        }
        _ => i + 1 + next_char_len(text, i + 1),
    }
}

fn scan_quoted_string(
    text: &str,
    start: usize,
    quote: u8,
    multiline: bool,
    escapes: bool,
    sql_double_quote: bool,
    scope: &'static str,
    out: &mut Emitter<'_>,
) -> usize {
    let bytes = text.as_bytes();
    let len = bytes.len();
    let mut i = start + 1;
    let mut seg = start;
    while i < len {
        let b = bytes[i];
        if b == b'\n' && !multiline {
            out.push(seg, i, scope);
            return i;
        }
        if escapes && b == b'\\' {
            out.push(seg, i, scope);
            let esc_end = scan_escape(text, i);
            out.push(i, esc_end, S_ESCAPE);
            i = esc_end;
            seg = i;
            continue;
        }
        if b == quote {
            if sql_double_quote && i + 1 < len && bytes[i + 1] == quote {
                out.push(seg, i, scope);
                out.push(i, i + 2, S_ESCAPE);
                i += 2;
                seg = i;
                continue;
            }
            i += 1;
            out.push(seg, i, scope);
            return i;
        }
        i += next_char_len(text, i);
    }
    out.push(seg, len, scope);
    len
}

fn scan_triple_string(
    text: &str,
    start: usize,
    quote: u8,
    escapes: bool,
    out: &mut Emitter<'_>,
) -> usize {
    let bytes = text.as_bytes();
    let len = bytes.len();
    let mut i = start + 3;
    let mut seg = start;
    while i < len {
        let b = bytes[i];
        if escapes && b == b'\\' {
            out.push(seg, i, S_STRING);
            let esc_end = scan_escape(text, i);
            out.push(i, esc_end, S_ESCAPE);
            i = esc_end;
            seg = i;
            continue;
        }
        if b == quote && i + 2 < len && bytes[i + 1] == quote && bytes[i + 2] == quote {
            i += 3;
            out.push(seg, i, S_STRING);
            return i;
        }
        i += next_char_len(text, i);
    }
    out.push(seg, len, S_STRING);
    len
}

fn scan_rust_raw_string(bytes: &[u8], start: usize) -> Option<usize> {
    let len = bytes.len();
    let mut i = start;
    if i < len && matches!(bytes[i], b'b' | b'c') {
        i += 1;
    }
    if i >= len || bytes[i] != b'r' {
        return None;
    }
    i += 1;
    let mut hashes = 0usize;
    while i < len && bytes[i] == b'#' {
        hashes += 1;
        i += 1;
    }
    if i >= len || bytes[i] != b'"' {
        return None;
    }
    i += 1;
    while i < len {
        if bytes[i] == b'"' {
            i += 1;
            let mut count = 0;
            while count < hashes && i + count < len && bytes[i + count] == b'#' {
                count += 1;
            }
            if count == hashes {
                return Some(i + count);
            }
        } else {
            i += 1;
        }
    }
    Some(len)
}

fn scan_block_comment(
    bytes: &[u8],
    start: usize,
    open: &[u8],
    close: &[u8],
    nested: bool,
) -> usize {
    let len = bytes.len();
    let mut i = start + open.len();
    let mut depth = 1usize;
    while i < len {
        if nested && bytes[i..].starts_with(open) {
            depth += 1;
            i += open.len();
        } else if bytes[i..].starts_with(close) {
            depth -= 1;
            i += close.len();
            if depth == 0 {
                return i;
            }
        } else {
            i += 1;
        }
    }
    len
}

fn scan_number(bytes: &[u8], start: usize) -> usize {
    let len = bytes.len();
    let mut i = start;
    if bytes[i] == b'0' && i + 1 < len {
        match bytes[i + 1] {
            b'x' | b'X' => {
                i += 2;
                while i < len && (bytes[i].is_ascii_hexdigit() || bytes[i] == b'_') {
                    i += 1;
                }
                return scan_number_suffix(bytes, i);
            }
            b'b' | b'B' => {
                i += 2;
                while i < len && matches!(bytes[i], b'0' | b'1' | b'_') {
                    i += 1;
                }
                return scan_number_suffix(bytes, i);
            }
            b'o' | b'O' => {
                i += 2;
                while i < len && matches!(bytes[i], b'0'..=b'7' | b'_') {
                    i += 1;
                }
                return scan_number_suffix(bytes, i);
            }
            _ => {}
        }
    }
    while i < len && (bytes[i].is_ascii_digit() || bytes[i] == b'_') {
        i += 1;
    }
    if i + 1 < len && bytes[i] == b'.' && bytes[i + 1].is_ascii_digit() {
        i += 2;
        while i < len && (bytes[i].is_ascii_digit() || bytes[i] == b'_') {
            i += 1;
        }
    }
    if i < len && matches!(bytes[i], b'e' | b'E') {
        let mut j = i + 1;
        if j < len && matches!(bytes[j], b'+' | b'-') {
            j += 1;
        }
        if j < len && bytes[j].is_ascii_digit() {
            i = j + 1;
            while i < len && (bytes[i].is_ascii_digit() || bytes[i] == b'_') {
                i += 1;
            }
        }
    }
    scan_number_suffix(bytes, i)
}

fn scan_number_suffix(bytes: &[u8], i: usize) -> usize {
    const SUFFIXES: &[&[u8]] = &[
        b"usize", b"isize", b"u128", b"i128", b"u64", b"i64", b"u32", b"i32", b"u16", b"i16",
        b"f64", b"f32", b"ull", b"ULL", b"u8", b"i8", b"ul", b"UL", b"ll", b"LL", b"u", b"U",
        b"l", b"L", b"f", b"F", b"n", b"j",
    ];
    let rest = &bytes[i..];
    for &suffix in SUFFIXES {
        if rest.starts_with(suffix)
            && !rest
                .get(suffix.len())
                .is_some_and(|&b| is_ident_continue_byte(b))
        {
            return i + suffix.len();
        }
    }
    i
}

fn try_char_literal(
    text: &str,
    prefix_start: usize,
    quote_start: usize,
    out: &mut Emitter<'_>,
) -> Option<usize> {
    let bytes = text.as_bytes();
    let len = bytes.len();
    if quote_start + 2 >= len || bytes[quote_start] != b'\'' {
        return None;
    }
    if bytes[quote_start + 1] == b'\\' {
        let esc_end = scan_escape(text, quote_start + 1);
        if esc_end < len && bytes[esc_end] == b'\'' {
            out.push(prefix_start, quote_start + 1, S_STRING);
            out.push(quote_start + 1, esc_end, S_ESCAPE);
            out.push(esc_end, esc_end + 1, S_STRING);
            return Some(esc_end + 1);
        }
        return None;
    }
    if matches!(bytes[quote_start + 1], b'\'' | b'\n' | b'\r') {
        return None;
    }
    let ch_len = next_char_len(text, quote_start + 1);
    let close = quote_start + 1 + ch_len;
    if close < len && bytes[close] == b'\'' {
        out.push(prefix_start, close + 1, S_STRING);
        return Some(close + 1);
    }
    None
}

fn is_all_caps_const(word: &str) -> bool {
    let bytes = word.as_bytes();
    if bytes.len() < 2 || !bytes[0].is_ascii_uppercase() {
        return false;
    }
    let mut has_upper = false;
    for &b in bytes {
        if b.is_ascii_uppercase() {
            has_upper = true;
        } else if !(b.is_ascii_digit() || b == b'_') {
            return false;
        }
    }
    has_upper
}

fn is_pascal_case(word: &str) -> bool {
    let bytes = word.as_bytes();
    bytes.len() >= 2
        && bytes[0].is_ascii_uppercase()
        && bytes[1..].iter().any(u8::is_ascii_lowercase)
}

#[inline]
fn next_non_ws(bytes: &[u8], mut i: usize) -> Option<u8> {
    while i < bytes.len() && matches!(bytes[i], b' ' | b'\t') {
        i += 1;
    }
    bytes.get(i).copied()
}

struct CodeSpec {
    line_comment: Option<&'static [u8]>,
    alt_line_comment: Option<&'static [u8]>,
    block_comment: Option<(&'static [u8], &'static [u8])>,
    nested_block_comment: bool,
    single_quote_strings: bool,
    char_literals: bool,
    rust_mode: bool,
    triple_quotes: bool,
    backtick_strings: bool,
    backtick_interpolation: bool,
    python_strings: bool,
    c_preprocessor: bool,
    at_decorators: bool,
    dollar_vars: bool,
    allow_dollar_ident: bool,
    ruby_sigils: bool,
    elixir_atoms: bool,
    sql_mode: bool,
    case_insensitive: bool,
    keywords: &'static [&'static str],
    constants: &'static [&'static str],
    special_vars: &'static [&'static str],
    builtin_types: &'static [&'static str],
}

fn lex_code(
    text: &str,
    spec: &CodeSpec,
    out: &mut Emitter<'_>,
    start_pos: usize,
    end_pos: usize,
    stop_on_brace: bool,
    depth: u8,
) -> usize {
    let bytes = text.as_bytes();
    let len = end_pos.min(bytes.len());
    let mut i = start_pos;
    let mut line_start = start_pos == 0;
    let mut after_dot = false;
    let mut expect_fn = false;
    let mut expect_type = false;
    let mut brace_depth = 0usize;

    // Shebang at byte 0 (except Rust `#![...]`).
    if i == 0 && bytes.starts_with(b"#!") && bytes.get(2) != Some(&b'[') {
        let end = find_line_end(bytes, i);
        out.push(i, end, S_COMMENT);
        i = end;
        line_start = false;
    }

    while i < len {
        let b = bytes[i];
        if b == b'\n' {
            i += 1;
            line_start = true;
            after_dot = false;
            continue;
        }
        if matches!(b, b' ' | b'\t' | b'\r') {
            i += 1;
            continue;
        }

        // Stop inside JS/TS template interpolation `${ ... }` when matching `}` is reached.
        if stop_on_brace {
            if b == b'{' {
                brace_depth += 1;
            } else if b == b'}' {
                if brace_depth == 0 {
                    return i;
                }
                brace_depth -= 1;
            }
        }

        // Block comments (checked before line comments so `--[[` beats `--` in Lua).
        if let Some((open, close)) = spec.block_comment
            && bytes[i..len].starts_with(open)
        {
            let end = scan_block_comment(&bytes[..len], i, open, close, spec.nested_block_comment);
            out.push(i, end, S_COMMENT);
            i = end;
            line_start = false;
            continue;
        }

        // Line comments.
        if let Some(lc) = spec.line_comment
            && bytes[i..len].starts_with(lc)
        {
            let end = find_line_end(&bytes[..len], i);
            out.push(i, end, S_COMMENT);
            i = end;
            line_start = false;
            continue;
        }
        if let Some(lc) = spec.alt_line_comment
            && bytes[i..len].starts_with(lc)
        {
            let end = find_line_end(&bytes[..len], i);
            out.push(i, end, S_COMMENT);
            i = end;
            line_start = false;
            continue;
        }

        // C/C++/C# preprocessor directives at start of line.
        if spec.c_preprocessor && line_start && b == b'#' {
            let mut j = i + 1;
            while j < len && matches!(bytes[j], b' ' | b'\t') {
                j += 1;
            }
            let dir_start = j;
            while j < len && bytes[j].is_ascii_alphabetic() {
                j += 1;
            }
            out.push(i, j, S_KEYWORD);
            let dir = &text[dir_start..j];
            i = j;
            if matches!(dir, "include" | "import") {
                while i < len && matches!(bytes[i], b' ' | b'\t') {
                    i += 1;
                }
                if i < len && bytes[i] == b'<' {
                    let s = i;
                    i += 1;
                    while i < len && !matches!(bytes[i], b'>' | b'\n') {
                        i += next_char_len(text, i);
                    }
                    if i < len && bytes[i] == b'>' {
                        i += 1;
                    }
                    out.push(s, i, S_STRING);
                }
            }
            line_start = false;
            continue;
        }

        line_start = false;

        // Rust raw/byte/c strings.
        if spec.rust_mode {
            if let Some(end) = scan_rust_raw_string(&bytes[..len], i) {
                out.push(i, end, S_STRING);
                i = end;
                after_dot = false;
                expect_fn = false;
                expect_type = false;
                continue;
            }
            if matches!(b, b'b' | b'c') && i + 1 < len && bytes[i + 1] == b'"' {
                out.push(i, i + 1, S_STRING);
                i = scan_quoted_string(
                    &text[..len],
                    i + 1,
                    b'"',
                    true,
                    true,
                    false,
                    S_STRING,
                    out,
                );
                after_dot = false;
                expect_fn = false;
                expect_type = false;
                continue;
            }
            if b == b'b'
                && i + 1 < len
                && bytes[i + 1] == b'\''
                && let Some(end) = try_char_literal(&text[..len], i, i + 1, out)
            {
                i = end;
                after_dot = false;
                expect_fn = false;
                expect_type = false;
                continue;
            }
        }

        // Python string prefixes: r"...", f"...", b"...", u"...", rf"""...""".
        if spec.python_strings && matches!(b, b'r' | b'R' | b'f' | b'F' | b'b' | b'B' | b'u' | b'U')
        {
            let mut p = i + 1;
            let mut is_raw = matches!(b, b'r' | b'R');
            if p < len && matches!(bytes[p], b'r' | b'R' | b'f' | b'F' | b'b' | b'B' | b'u' | b'U')
            {
                is_raw |= matches!(bytes[p], b'r' | b'R');
                p += 1;
            }
            if p < len && matches!(bytes[p], b'"' | b'\'') {
                let quote = bytes[p];
                out.push(i, p, S_STRING);
                if p + 2 < len && bytes[p + 1] == quote && bytes[p + 2] == quote {
                    i = scan_triple_string(&text[..len], p, quote, !is_raw, out);
                } else {
                    i = scan_quoted_string(
                        &text[..len],
                        p,
                        quote,
                        false,
                        !is_raw,
                        false,
                        S_STRING,
                        out,
                    );
                }
                after_dot = false;
                expect_fn = false;
                expect_type = false;
                continue;
            }
        }

        // Triple-quoted strings (`"""` or `'''`).
        if spec.triple_quotes
            && matches!(b, b'"' | b'\'')
            && (b == b'"' || spec.single_quote_strings)
            && i + 2 < len
            && bytes[i + 1] == b
            && bytes[i + 2] == b
        {
            i = scan_triple_string(&text[..len], i, b, true, out);
            after_dot = false;
            expect_fn = false;
            expect_type = false;
            continue;
        }

        // Double-quoted strings.
        if b == b'"' {
            let multiline = spec.rust_mode || spec.sql_mode;
            let scope = if spec.sql_mode { S_VARIABLE } else { S_STRING };
            i = scan_quoted_string(
                &text[..len],
                i,
                b'"',
                multiline,
                !spec.sql_mode,
                false,
                scope,
                out,
            );
            after_dot = false;
            expect_fn = false;
            expect_type = false;
            continue;
        }

        // Single-quoted strings, char literals, or Rust lifetimes.
        if b == b'\'' {
            if spec.single_quote_strings {
                i = scan_quoted_string(
                    &text[..len],
                    i,
                    b'\'',
                    spec.sql_mode,
                    !spec.sql_mode,
                    spec.sql_mode,
                    S_STRING,
                    out,
                );
            } else if spec.char_literals
                && let Some(end) = try_char_literal(&text[..len], i, i, out)
            {
                i = end;
            } else if spec.rust_mode
                && i + 1 < len
                && (is_ident_start_byte(bytes[i + 1]) || bytes[i + 1] == b'_')
            {
                let end = scan_ident(&text[..len], i + 1, false);
                out.push(i, end, S_VARIABLE);
                i = end;
            } else {
                out.push(i, i + 1, S_PUNCTUATION);
                i += 1;
            }
            after_dot = false;
            expect_fn = false;
            expect_type = false;
            continue;
        }

        // Backtick strings (JS/TS template literals, Go raw strings, SQL quoted idents).
        if b == b'`' && spec.backtick_strings {
            if spec.backtick_interpolation && depth < 8 {
                i = scan_template_string(&text[..len], i, spec, out, depth + 1);
            } else {
                let scope = if spec.sql_mode { S_VARIABLE } else { S_STRING };
                i = scan_quoted_string(&text[..len], i, b'`', true, false, false, scope, out);
            }
            after_dot = false;
            expect_fn = false;
            expect_type = false;
            continue;
        }

        // Decorators / annotations / Elixir module attributes / Ruby ivars (`@name`).
        if b == b'@' && (spec.at_decorators || spec.ruby_sigils || spec.elixir_atoms) {
            let mut j = i + 1;
            if spec.ruby_sigils && j < len && bytes[j] == b'@' {
                j += 1;
            }
            if j < len && is_ident_start_byte(bytes[j]) {
                let end = scan_ident(&text[..len], j, false);
                let scope = if spec.ruby_sigils || spec.elixir_atoms {
                    S_VARIABLE
                } else {
                    S_FUNCTION
                };
                out.push(i, end, scope);
                i = end;
                after_dot = false;
                continue;
            }
        }

        // PHP / Ruby / SQL `$var` variables.
        if b == b'$' && (spec.dollar_vars || spec.ruby_sigils || spec.sql_mode) {
            let j = i + 1;
            if j < len && (is_ident_continue_byte(bytes[j]) || bytes[j] == b'$') {
                let end = scan_ident(&text[..len], j, false);
                out.push(i, end, S_VARIABLE);
                i = end;
                after_dot = false;
                continue;
            }
        }

        // Ruby symbols / Elixir atoms (`:name`, excluding `::`).
        if b == b':'
            && (spec.ruby_sigils || spec.elixir_atoms)
            && i + 1 < len
            && is_ident_start_byte(bytes[i + 1])
            && (i == 0 || bytes[i - 1] != b':')
        {
            let end = scan_ident(&text[..len], i + 1, false);
            out.push(i, end, S_CONSTANT);
            i = end;
            after_dot = false;
            continue;
        }

        // Numbers.
        if b.is_ascii_digit() {
            let end = scan_number(&bytes[..len], i);
            out.push(i, end, S_NUMBER);
            i = end;
            after_dot = false;
            expect_fn = false;
            expect_type = false;
            continue;
        }

        // Identifiers, keywords, types, functions, constants, Rust macros.
        if is_ident_start_byte(b) || (spec.allow_dollar_ident && b == b'$') || b >= 0x80 {
            let is_non_ascii_ident = b >= 0x80
                && text[i..]
                    .chars()
                    .next()
                    .is_some_and(|c| c.is_alphabetic() || c == '_');
            if b < 0x80 || is_non_ascii_ident {
                let end = scan_ident(&text[..len], i, spec.allow_dollar_ident);
                let word = &text[i..end];

                // Rust macro invocation: `ident!(` / `ident![` / `ident!{`
                if spec.rust_mode
                    && end < len
                    && bytes[end] == b'!'
                    && bytes.get(end + 1) != Some(&b'=')
                    && matches!(next_non_ws(&bytes[..len], end + 1), Some(b'(' | b'{' | b'['))
                {
                    out.push(i, end, S_FUNCTION);
                    out.push(end, end + 1, S_OPERATOR);
                    i = end + 1;
                    after_dot = false;
                    expect_fn = false;
                    expect_type = false;
                    continue;
                }

                let mut lower_buf = [0u8; 32];
                let lookup = if spec.case_insensitive {
                    lower_ascii(word, &mut lower_buf).unwrap_or(word)
                } else {
                    word
                };

                let next_byte = next_non_ws(&bytes[..len], end);
                let is_call = next_byte == Some(b'(')
                    || (spec.rust_mode && bytes[end..len].starts_with(b"::<"));

                let scope = if spec.keywords.binary_search(&lookup).is_ok() {
                    expect_fn = matches!(
                        lookup,
                        "fn" | "def" | "func" | "function" | "fun" | "defp" | "defmacro"
                    );
                    expect_type = matches!(
                        lookup,
                        "struct"
                            | "enum"
                            | "trait"
                            | "class"
                            | "interface"
                            | "type"
                            | "impl"
                            | "extends"
                            | "implements"
                            | "union"
                            | "protocol"
                            | "actor"
                            | "record"
                            | "object"
                            | "message"
                            | "service"
                    );
                    after_dot = false;
                    Some(S_KEYWORD)
                } else if spec.constants.binary_search(&lookup).is_ok() {
                    expect_fn = false;
                    expect_type = false;
                    after_dot = false;
                    Some(S_CONSTANT)
                } else if spec.special_vars.binary_search(&lookup).is_ok() {
                    expect_fn = false;
                    expect_type = false;
                    after_dot = false;
                    Some(S_VARIABLE)
                } else if spec.builtin_types.binary_search(&lookup).is_ok() {
                    expect_fn = false;
                    expect_type = false;
                    after_dot = false;
                    Some(S_TYPE)
                } else if expect_fn {
                    expect_fn = false;
                    expect_type = false;
                    after_dot = false;
                    Some(S_FUNCTION)
                } else if expect_type {
                    expect_type = false;
                    after_dot = false;
                    Some(S_TYPE)
                } else if is_call {
                    after_dot = false;
                    if is_pascal_case(word) && !spec.sql_mode {
                        Some(S_TYPE)
                    } else {
                        Some(S_FUNCTION)
                    }
                } else if after_dot {
                    after_dot = false;
                    Some(S_VARIABLE)
                } else if is_all_caps_const(word) {
                    Some(S_CONSTANT)
                } else if is_pascal_case(word) {
                    Some(S_TYPE)
                } else {
                    None
                };

                if let Some(scope) = scope {
                    out.push(i, end, scope);
                }
                i = end;
                continue;
            }
        }

        // JSX/TSX closing tag name `</tag`
        if spec.backtick_interpolation
            && b == b'<'
            && i + 2 < len
            && bytes[i + 1] == b'/'
            && bytes[i + 2].is_ascii_lowercase()
        {
            out.push(i, i + 2, S_OPERATOR);
            let end = scan_ident(&text[..len], i + 2, false);
            out.push(i + 2, end, S_KEYWORD);
            i = end;
            after_dot = false;
            expect_fn = false;
            expect_type = false;
            continue;
        }

        // Operators and punctuation.
        match b {
            b'.' => {
                if i + 1 < len && bytes[i + 1] == b'.' {
                    let end = if i + 2 < len && matches!(bytes[i + 2], b'=' | b'.') {
                        i + 3
                    } else {
                        i + 2
                    };
                    out.push(i, end, S_OPERATOR);
                    i = end;
                    after_dot = false;
                } else {
                    out.push(i, i + 1, S_PUNCTUATION);
                    i += 1;
                    after_dot = true;
                }
                expect_fn = false;
                expect_type = false;
            }
            b':' => {
                if i + 1 < len && bytes[i + 1] == b':' {
                    out.push(i, i + 2, S_OPERATOR);
                    i += 2;
                } else if i + 1 < len && bytes[i + 1] == b'=' {
                    out.push(i, i + 2, S_OPERATOR);
                    i += 2;
                } else {
                    out.push(i, i + 1, S_PUNCTUATION);
                    i += 1;
                }
                after_dot = false;
                expect_fn = false;
                expect_type = false;
            }
            b'(' | b')' | b'[' | b']' | b'{' | b'}' | b',' | b';' => {
                out.push(i, i + 1, S_PUNCTUATION);
                i += 1;
                after_dot = false;
                expect_fn = false;
                expect_type = false;
            }
            b'+' | b'-' | b'*' | b'/' | b'%' | b'=' | b'<' | b'>' | b'!' | b'&' | b'|' | b'^'
            | b'~' | b'?' => {
                let start = i;
                i += 1;
                if i < len
                    && matches!(
                        (b, bytes[i]),
                        (b'=', b'=')
                            | (b'=', b'>')
                            | (b'-', b'>')
                            | (b'-', b'-')
                            | (b'+', b'+')
                            | (b'!', b'=')
                            | (b'<', b'=')
                            | (b'>', b'=')
                            | (b'<', b'<')
                            | (b'>', b'>')
                            | (b'&', b'&')
                            | (b'|', b'|')
                            | (b'|', b'>')
                            | (b'?', b'?')
                            | (b'?', b'.')
                            | (b'*', b'*')
                            | (b'+', b'=')
                            | (b'-', b'=')
                            | (b'*', b'=')
                            | (b'/', b'=')
                            | (b'%', b'=')
                            | (b'&', b'=')
                            | (b'|', b'=')
                            | (b'^', b'=')
                    )
                {
                    i += 1;
                    if i < len
                        && bytes[i] == b'='
                        && matches!(
                            (bytes[start], bytes[start + 1]),
                            (b'=', b'=')
                                | (b'!', b'=')
                                | (b'<', b'<')
                                | (b'>', b'>')
                                | (b'*', b'*')
                                | (b'&', b'&')
                                | (b'|', b'|')
                                | (b'?', b'?')
                        )
                    {
                        i += 1;
                    }
                }
                out.push(start, i, S_OPERATOR);
                after_dot = false;
                expect_fn = false;
                expect_type = false;
            }
            b'#' => {
                out.push(i, i + 1, S_PUNCTUATION);
                i += 1;
                after_dot = false;
            }
            _ => {
                i += next_char_len(text, i);
                after_dot = false;
                expect_fn = false;
                expect_type = false;
            }
        }
    }
    i
}

fn scan_template_string(
    text: &str,
    start: usize,
    spec: &CodeSpec,
    out: &mut Emitter<'_>,
    depth: u8,
) -> usize {
    let bytes = text.as_bytes();
    let len = bytes.len();
    let mut i = start + 1;
    let mut seg = start;
    while i < len {
        let b = bytes[i];
        if b == b'\\' {
            out.push(seg, i, S_STRING);
            let esc_end = scan_escape(text, i);
            out.push(i, esc_end, S_ESCAPE);
            i = esc_end;
            seg = i;
            continue;
        }
        if b == b'$' && i + 1 < len && bytes[i + 1] == b'{' {
            out.push(seg, i, S_STRING);
            out.push(i, i + 2, S_KEYWORD);
            i = lex_code(text, spec, out, i + 2, len, true, depth);
            if i < len && bytes[i] == b'}' {
                out.push(i, i + 1, S_KEYWORD);
                i += 1;
            }
            seg = i;
            continue;
        }
        if b == b'`' {
            i += 1;
            out.push(seg, i, S_STRING);
            return i;
        }
        i += next_char_len(text, i);
    }
    out.push(seg, len, S_STRING);
    len
}

fn lex_json(text: &str, out: &mut Emitter<'_>) {
    let bytes = text.as_bytes();
    let len = bytes.len();
    let mut i = 0;
    while i < len {
        let b = bytes[i];
        match b {
            b' ' | b'\t' | b'\r' | b'\n' => i += 1,
            b'/' if i + 1 < len && bytes[i + 1] == b'/' => {
                let end = find_line_end(bytes, i);
                out.push(i, end, S_COMMENT);
                i = end;
            }
            b'/' if i + 1 < len && bytes[i + 1] == b'*' => {
                let end = scan_block_comment(bytes, i, b"/*", b"*/", false);
                out.push(i, end, S_COMMENT);
                i = end;
            }
            b'"' => {
                // Peek end of string to see if it is an object key followed by `:`.
                let mut end = i + 1;
                while end < len {
                    match bytes[end] {
                        b'\\' => end = scan_escape(text, end),
                        b'"' => {
                            end += 1;
                            break;
                        }
                        b'\n' => break,
                        _ => end += next_char_len(text, end),
                    }
                }
                let is_key = next_non_ws(bytes, end) == Some(b':');
                let scope = if is_key { S_VARIABLE } else { S_STRING };
                i = scan_quoted_string(text, i, b'"', false, true, false, scope, out);
            }
            b'-' if i + 1 < len && bytes[i + 1].is_ascii_digit() => {
                let end = scan_number(bytes, i + 1);
                out.push(i, end, S_NUMBER);
                i = end;
            }
            b'0'..=b'9' => {
                let end = scan_number(bytes, i);
                out.push(i, end, S_NUMBER);
                i = end;
            }
            b'{' | b'}' | b'[' | b']' | b',' | b':' => {
                out.push(i, i + 1, S_PUNCTUATION);
                i += 1;
            }
            _ if is_ident_start_byte(b) => {
                let end = scan_ident(text, i, false);
                if matches!(&text[i..end], "true" | "false" | "null") {
                    out.push(i, end, S_CONSTANT);
                }
                i = end;
            }
            _ => i += next_char_len(text, i),
        }
    }
}

fn lex_yaml(text: &str, out: &mut Emitter<'_>) {
    let bytes = text.as_bytes();
    let len = bytes.len();
    let mut offset = 0;
    while offset < len {
        let line_end = find_line_end(bytes, offset);
        let line = &text[offset..line_end];
        let trimmed = line.trim_start_matches([' ', '\t']);
        let indent = line.len() - trimmed.len();
        let pos = offset + indent;

        if trimmed.is_empty() {
            offset = (line_end + 1).min(len);
            continue;
        }
        if trimmed.starts_with('#') {
            out.push(pos, line_end, S_COMMENT);
            offset = (line_end + 1).min(len);
            continue;
        }
        if (trimmed == "---"
            || trimmed == "..."
            || trimmed.starts_with("--- ")
            || trimmed.starts_with("... "))
            && indent == 0
        {
            out.push(pos, pos + 3, S_KEYWORD);
            offset = (line_end + 1).min(len);
            continue;
        }

        let mut i = pos;
        if bytes[i] == b'-' && (i + 1 == line_end || matches!(bytes[i + 1], b' ' | b'\t')) {
            out.push(i, i + 1, S_PUNCTUATION);
            i += 1;
            while i < line_end && matches!(bytes[i], b' ' | b'\t') {
                i += 1;
            }
        }

        // Check for mapping key (`key:` followed by space, tab, or EOL).
        if i < line_end
            && !matches!(bytes[i], b'#' | b'[' | b'{' | b'"' | b'\'' | b'&' | b'*')
            && let Some(colon_rel) = find_yaml_colon(&bytes[i..line_end])
        {
            let key_end = i + colon_rel;
            let trimmed_key_end = text[i..key_end].trim_end().len() + i;
            out.push(i, trimmed_key_end, S_VARIABLE);
            out.push(key_end, key_end + 1, S_PUNCTUATION);
            i = key_end + 1;
            lex_yaml_value(text, i, line_end, out);
        } else {
            lex_yaml_value(text, i, line_end, out);
        }

        offset = (line_end + 1).min(len);
    }
}

fn find_yaml_colon(line: &[u8]) -> Option<usize> {
    for (idx, &b) in line.iter().enumerate() {
        if b == b'#' && (idx == 0 || matches!(line[idx - 1], b' ' | b'\t')) {
            return None;
        }
        if b == b':' && (idx + 1 == line.len() || matches!(line[idx + 1], b' ' | b'\t')) {
            return (idx > 0).then_some(idx);
        }
    }
    None
}

fn lex_yaml_value(text: &str, start: usize, end: usize, out: &mut Emitter<'_>) {
    let bytes = text.as_bytes();
    let mut i = start;
    while i < end && matches!(bytes[i], b' ' | b'\t') {
        i += 1;
    }
    if i >= end {
        return;
    }
    while i < end && matches!(bytes[i], b'&' | b'*' | b'!') {
        let mut j = i + 1;
        while j < end && !matches!(bytes[j], b' ' | b'\t' | b',' | b']' | b'}') {
            j += next_char_len(text, j);
        }
        out.push(i, j, S_TYPE);
        i = j;
        while i < end && matches!(bytes[i], b' ' | b'\t') {
            i += 1;
        }
    }
    if i >= end {
        return;
    }
    if bytes[i] == b'#' {
        out.push(i, end, S_COMMENT);
        return;
    }
    if matches!(bytes[i], b'|' | b'>') {
        out.push(i, end, S_OPERATOR);
        return;
    }
    if matches!(bytes[i], b'[' | b'{') {
        // Flow collection.
        while i < end {
            let b = bytes[i];
            match b {
                b' ' | b'\t' => i += 1,
                b'#' => {
                    out.push(i, end, S_COMMENT);
                    return;
                }
                b'"' => {
                    i = scan_quoted_string(&text[..end], i, b'"', false, true, false, S_STRING, out)
                }
                b'\'' => {
                    i = scan_quoted_string(
                        &text[..end],
                        i,
                        b'\'',
                        false,
                        false,
                        true,
                        S_STRING,
                        out,
                    )
                }
                b'[' | b']' | b'{' | b'}' | b',' | b':' => {
                    out.push(i, i + 1, S_PUNCTUATION);
                    i += 1;
                }
                _ => {
                    let s = i;
                    while i < end && !matches!(bytes[i], b',' | b']' | b'}' | b':' | b'#') {
                        i += next_char_len(text, i);
                    }
                    let token_end = text[s..i].trim_end().len() + s;
                    if token_end > s {
                        let scope = classify_yaml_scalar(&text[s..token_end]);
                        out.push(s, token_end, scope);
                    }
                }
            }
        }
        return;
    }
    if bytes[i] == b'"' {
        let after = scan_quoted_string(&text[..end], i, b'"', false, true, false, S_STRING, out);
        lex_yaml_trailing_comment(bytes, after, end, out);
        return;
    }
    if bytes[i] == b'\'' {
        let after = scan_quoted_string(&text[..end], i, b'\'', false, false, true, S_STRING, out);
        lex_yaml_trailing_comment(bytes, after, end, out);
        return;
    }

    // Plain scalar with possible trailing ` # comment`.
    let mut val_end = end;
    for idx in i..end {
        if bytes[idx] == b'#' && idx > i && matches!(bytes[idx - 1], b' ' | b'\t') {
            val_end = idx;
            break;
        }
    }
    let trimmed_end = text[i..val_end].trim_end().len() + i;
    if trimmed_end > i {
        out.push(i, trimmed_end, classify_yaml_scalar(&text[i..trimmed_end]));
    }
    if val_end < end {
        out.push(val_end, end, S_COMMENT);
    }
}

fn lex_yaml_trailing_comment(bytes: &[u8], mut i: usize, end: usize, out: &mut Emitter<'_>) {
    while i < end && matches!(bytes[i], b' ' | b'\t') {
        i += 1;
    }
    if i < end && bytes[i] == b'#' {
        out.push(i, end, S_COMMENT);
    }
}

fn classify_yaml_scalar(s: &str) -> &'static str {
    if matches!(
        s,
        "true"
            | "false"
            | "True"
            | "False"
            | "TRUE"
            | "FALSE"
            | "null"
            | "Null"
            | "NULL"
            | "~"
            | "yes"
            | "no"
            | "Yes"
            | "No"
    ) {
        return S_CONSTANT;
    }
    if is_yaml_number(s) {
        return S_NUMBER;
    }
    S_STRING
}

fn is_yaml_number(s: &str) -> bool {
    let s = s.strip_prefix(['-', '+']).unwrap_or(s);
    if s.is_empty() {
        return false;
    }
    if let Some(hex) = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
        return !hex.is_empty() && hex.bytes().all(|b| b.is_ascii_hexdigit() || b == b'_');
    }
    s.bytes().next().is_some_and(|b| b.is_ascii_digit())
        && s.bytes()
            .all(|b| b.is_ascii_digit() || matches!(b, b'.' | b'_' | b'e' | b'E' | b'+' | b'-'))
        && s.parse::<f64>().is_ok()
}

fn lex_toml(text: &str, out: &mut Emitter<'_>) {
    let bytes = text.as_bytes();
    let len = bytes.len();
    let mut i = 0;
    let mut line_start = true;
    let mut in_value = false;
    let mut bracket_depth = 0usize;

    while i < len {
        let b = bytes[i];
        if b == b'\n' {
            i += 1;
            line_start = true;
            if bracket_depth == 0 {
                in_value = false;
            }
            continue;
        }
        if matches!(b, b' ' | b'\t' | b'\r') {
            i += 1;
            continue;
        }
        if b == b'#'
            && (i == 0
                || matches!(
                    bytes[i - 1],
                    b'\n' | b'\r' | b' ' | b'\t' | b';' | b'&' | b'|' | b'(' | b'`'
                ))
        {
            let end = find_line_end(bytes, i);
            out.push(i, end, S_COMMENT);
            i = end;
            continue;
        }
        if line_start && b == b'[' {
            let double = i + 1 < len && bytes[i + 1] == b'[';
            let open_end = i + if double { 2 } else { 1 };
            out.push(i, open_end, S_PUNCTUATION);
            let mut j = open_end;
            while j < len && !matches!(bytes[j], b']' | b'\n') {
                j += next_char_len(text, j);
            }
            out.push(open_end, j, S_TITLE);
            if j < len && bytes[j] == b']' {
                let close_end = if double && j + 1 < len && bytes[j + 1] == b']' {
                    j + 2
                } else {
                    j + 1
                };
                out.push(j, close_end, S_PUNCTUATION);
                i = close_end;
            } else {
                i = j;
            }
            line_start = false;
            continue;
        }
        line_start = false;

        if matches!(b, b'"' | b'\'') {
            let escapes = b == b'"';
            if i + 2 < len && bytes[i + 1] == b && bytes[i + 2] == b {
                i = scan_triple_string(text, i, b, escapes, out);
            } else {
                let scope = if in_value { S_STRING } else { S_VARIABLE };
                i = scan_quoted_string(text, i, b, false, escapes, false, scope, out);
            }
            continue;
        }
        if b == b'=' {
            out.push(i, i + 1, S_OPERATOR);
            i += 1;
            in_value = true;
            continue;
        }
        if matches!(b, b'[' | b'{') {
            bracket_depth += 1;
            out.push(i, i + 1, S_PUNCTUATION);
            i += 1;
            continue;
        }
        if matches!(b, b']' | b'}') {
            bracket_depth = bracket_depth.saturating_sub(1);
            out.push(i, i + 1, S_PUNCTUATION);
            i += 1;
            continue;
        }
        if matches!(b, b',' | b'.') {
            out.push(i, i + 1, S_PUNCTUATION);
            i += 1;
            continue;
        }
        if in_value && (b.is_ascii_digit() || (matches!(b, b'+' | b'-') && i + 1 < len && bytes[i + 1].is_ascii_digit())) {
            let start = i;
            if matches!(b, b'+' | b'-') {
                i += 1;
            }
            i = scan_number(bytes, i);
            // ISO date/time continuation (e.g. 2026-01-02T03:04:05Z).
            while i < len
                && matches!(
                    bytes[i],
                    b'-' | b':' | b'T' | b't' | b'Z' | b'z' | b'.' | b'+'
                )
            {
                i += 1;
                while i < len && bytes[i].is_ascii_digit() {
                    i += 1;
                }
            }
            out.push(start, i, S_NUMBER);
            continue;
        }
        if is_ident_start_byte(b) || b == b'-' {
            let start = i;
            while i < len && (is_ident_continue_byte(bytes[i]) || bytes[i] == b'-') {
                i += 1;
            }
            let word = &text[start..i];
            let scope = if in_value && matches!(word, "true" | "false" | "inf" | "nan") {
                S_CONSTANT
            } else if !in_value || next_non_ws(bytes, i) == Some(b'=') {
                S_VARIABLE
            } else {
                S_STRING
            };
            out.push(start, i, scope);
            continue;
        }
        i += next_char_len(text, i);
    }
}

fn lex_shell(text: &str, powershell: bool, out: &mut Emitter<'_>) {
    let bytes = text.as_bytes();
    let len = bytes.len();
    let mut i = 0;
    let mut cmd_start = true;

    while i < len {
        let b = bytes[i];
        if b == b'\n' {
            i += 1;
            cmd_start = true;
            continue;
        }
        if matches!(b, b' ' | b'\t' | b'\r') {
            i += 1;
            continue;
        }
        if b == b'#'
            && (i == 0
                || matches!(
                    bytes[i - 1],
                    b'\n' | b'\r' | b' ' | b'\t' | b';' | b'&' | b'|' | b'(' | b'`'
                ))
        {
            let end = find_line_end(bytes, i);
            out.push(i, end, S_COMMENT);
            i = end;
            continue;
        }
        if b == b'\'' {
            i = scan_quoted_string(text, i, b'\'', true, false, false, S_STRING, out);
            cmd_start = false;
            continue;
        }
        if b == b'"' {
            // Double-quoted shell string with `$var` and escape highlighting.
            let mut j = i + 1;
            let mut seg = i;
            while j < len {
                match bytes[j] {
                    b'\\' if !powershell => {
                        out.push(seg, j, S_STRING);
                        let esc_end = if j + 1 < len {
                            j + 1 + next_char_len(text, j + 1)
                        } else {
                            len
                        };
                        out.push(j, esc_end, S_ESCAPE);
                        j = esc_end;
                        seg = j;
                    }
                    b'$' => {
                        let var_end = scan_shell_var(text, j);
                        if var_end > j + 1 {
                            out.push(seg, j, S_STRING);
                            out.push(j, var_end, S_VARIABLE);
                            j = var_end;
                            seg = j;
                        } else {
                            j += 1;
                        }
                    }
                    b'"' => {
                        j += 1;
                        out.push(seg, j, S_STRING);
                        seg = j;
                        break;
                    }
                    _ => j += next_char_len(text, j),
                }
            }
            if seg < j {
                out.push(seg, j, S_STRING);
            }
            i = j;
            cmd_start = false;
            continue;
        }
        if b == b'$' {
            let end = scan_shell_var(text, i);
            if end > i + 1 {
                let word = &text[i..end];
                let scope = if powershell
                    && (word.eq_ignore_ascii_case("$true")
                        || word.eq_ignore_ascii_case("$false")
                        || word.eq_ignore_ascii_case("$null"))
                {
                    S_CONSTANT
                } else {
                    S_VARIABLE
                };
                out.push(i, end, scope);
                i = end;
            } else {
                out.push(i, i + 1, S_OPERATOR);
                i += 1;
            }
            cmd_start = false;
            continue;
        }
        if b == b'-' && !cmd_start && i + 1 < len && (bytes[i + 1].is_ascii_alphanumeric() || bytes[i + 1] == b'-') {
            let start = i;
            i += 1;
            while i < len && (bytes[i].is_ascii_alphanumeric() || matches!(bytes[i], b'-' | b'_')) {
                i += 1;
            }
            out.push(start, i, S_CONSTANT);
            continue;
        }
        if b.is_ascii_digit() {
            let end = scan_number(bytes, i);
            out.push(i, end, S_NUMBER);
            i = end;
            cmd_start = false;
            continue;
        }
        if is_ident_start_byte(b) {
            let end = scan_ident(text, i, false);
            let word = &text[i..end];
            if end < len && bytes[end] == b'=' {
                out.push(i, end, S_VARIABLE);
                out.push(end, end + 1, S_OPERATOR);
                i = end + 1;
                cmd_start = false;
                continue;
            }
            let kw_list = if powershell {
                KW_POWERSHELL
            } else {
                KW_SHELL
            };
            let mut lower_buf = [0u8; 32];
            let key = if powershell {
                lower_ascii(word, &mut lower_buf).unwrap_or(word)
            } else {
                word
            };
            if kw_list.binary_search(&key).is_ok() {
                out.push(i, end, S_KEYWORD);
                cmd_start = matches!(key, "then" | "do" | "else" | "elif" | "if" | "while");
            } else if matches!(key, "true" | "false") {
                out.push(i, end, S_CONSTANT);
                cmd_start = false;
            } else if cmd_start || next_non_ws(bytes, end) == Some(b'(') {
                out.push(i, end, S_FUNCTION);
                cmd_start = false;
            }
            i = end;
            continue;
        }
        match b {
            b'|' | b'&' | b';' => {
                let start = i;
                i += 1;
                if i < len && bytes[i] == b && b != b';' {
                    i += 1;
                }
                out.push(start, i, S_OPERATOR);
                cmd_start = true;
            }
            b'>' | b'<' | b'=' | b'!' => {
                let start = i;
                i += 1;
                if i < len && matches!(bytes[i], b'>' | b'<' | b'=' | b'&') {
                    i += 1;
                }
                out.push(start, i, S_OPERATOR);
                cmd_start = false;
            }
            b'(' | b')' | b'{' | b'}' | b'[' | b']' => {
                out.push(i, i + 1, S_PUNCTUATION);
                i += 1;
                cmd_start = matches!(b, b'(' | b'{');
            }
            _ => {
                i += next_char_len(text, i);
                cmd_start = false;
            }
        }
    }
}

fn scan_shell_var(text: &str, start: usize) -> usize {
    let bytes = text.as_bytes();
    let len = bytes.len();
    if start + 1 >= len {
        return start + 1;
    }
    match bytes[start + 1] {
        b'{' => {
            let mut i = start + 2;
            while i < len && !matches!(bytes[i], b'}' | b'\n') {
                i += next_char_len(text, i);
            }
            if i < len && bytes[i] == b'}' {
                i += 1;
            }
            i
        }
        b'?' | b'$' | b'!' | b'@' | b'*' | b'#' | b'-' => start + 2,
        b if b.is_ascii_digit() => start + 2,
        b if is_ident_start_byte(b) => scan_ident(text, start + 1, false),
        _ => start + 1,
    }
}

fn lex_markup(text: &str, out: &mut Emitter<'_>) {
    let bytes = text.as_bytes();
    let len = bytes.len();
    let mut i = 0;

    while i < len {
        if bytes[i..].starts_with(b"<!--") {
            let end = scan_block_comment(bytes, i, b"<!--", b"-->", false);
            out.push(i, end, S_COMMENT);
            i = end;
            continue;
        }
        if bytes[i..].starts_with(b"<![CDATA[") {
            let end = scan_block_comment(bytes, i, b"<![CDATA[", b"]]>", false);
            out.push(i, end, S_STRING);
            i = end;
            continue;
        }
        if bytes[i] == b'<'
            && i + 1 < len
            && (bytes[i + 1].is_ascii_alphabetic() || matches!(bytes[i + 1], b'/' | b'!' | b'?'))
        {
            let tag_open = i;
            i += 1;
            let closing = bytes[i] == b'/';
            let special = matches!(bytes[i], b'!' | b'?');
            if matches!(bytes[i], b'/' | b'!' | b'?') {
                i += 1;
            }
            out.push(tag_open, i, S_PUNCTUATION);
            let name_start = i;
            while i < len
                && (bytes[i].is_ascii_alphanumeric() || matches!(bytes[i], b'-' | b'_' | b':'))
            {
                i += 1;
            }
            let tag_name = &text[name_start..i];
            if i > name_start {
                let scope = if special {
                    S_KEYWORD
                } else if is_pascal_case(tag_name) {
                    S_TYPE
                } else {
                    S_KEYWORD
                };
                out.push(name_start, i, scope);
            }
            // Attributes until `>` or `/>` or `?>`.
            let mut self_closing = false;
            while i < len {
                let b = bytes[i];
                if matches!(b, b' ' | b'\t' | b'\r' | b'\n') {
                    i += 1;
                } else if b == b'>' {
                    out.push(i, i + 1, S_PUNCTUATION);
                    i += 1;
                    break;
                } else if matches!(b, b'/' | b'?') && i + 1 < len && bytes[i + 1] == b'>' {
                    self_closing = true;
                    out.push(i, i + 2, S_PUNCTUATION);
                    i += 2;
                    break;
                } else if b == b'=' {
                    out.push(i, i + 1, S_OPERATOR);
                    i += 1;
                } else if matches!(b, b'"' | b'\'') {
                    i = scan_quoted_string(text, i, b, true, false, false, S_STRING, out);
                } else if b.is_ascii_alphabetic() || matches!(b, b'_' | b':' | b'@' | b'v') {
                    let attr_start = i;
                    while i < len
                        && (bytes[i].is_ascii_alphanumeric()
                            || matches!(bytes[i], b'-' | b'_' | b':' | b'.' | b'@'))
                    {
                        i += 1;
                    }
                    out.push(attr_start, i, S_VARIABLE);
                } else {
                    i += next_char_len(text, i);
                }
            }
            // Skip raw-text contents of `<script>` / `<style>` until their
            // matching close tag so `<` inside JS/TS generics or comparisons
            // never corrupts HTML tag scanning.
            if !closing
                && !special
                && !self_closing
                && (tag_name.eq_ignore_ascii_case("script")
                    || tag_name.eq_ignore_ascii_case("style"))
            {
                let close_len = 2 + tag_name.len();
                while i + close_len <= len {
                    if bytes[i] == b'<'
                        && bytes[i + 1] == b'/'
                        && text[i + 2..i + close_len].eq_ignore_ascii_case(tag_name)
                        && (i + close_len == len
                            || matches!(
                                bytes[i + close_len],
                                b'>' | b' ' | b'\t' | b'\r' | b'\n' | b'/'
                            ))
                    {
                        break;
                    }
                    i += next_char_len(text, i);
                }
            }
            continue;
        }
        if bytes[i] == b'&' {
            let start = i;
            let mut j = i + 1;
            if j < len && bytes[j] == b'#' {
                j += 1;
                if j < len && matches!(bytes[j], b'x' | b'X') {
                    j += 1;
                }
            }
            let body = j;
            while j < len && bytes[j].is_ascii_alphanumeric() && j - start < 16 {
                j += 1;
            }
            if j > body && j < len && bytes[j] == b';' {
                out.push(start, j + 1, S_ESCAPE);
                i = j + 1;
                continue;
            }
        }
        i += next_char_len(text, i);
    }
}

fn lex_css(text: &str, scss: bool, out: &mut Emitter<'_>) {
    let bytes = text.as_bytes();
    let len = bytes.len();
    let mut i = 0;
    let mut brace_depth = 0usize;

    while i < len {
        let b = bytes[i];
        if matches!(b, b' ' | b'\t' | b'\r' | b'\n') {
            i += 1;
            continue;
        }
        if bytes[i..].starts_with(b"/*") {
            let end = scan_block_comment(bytes, i, b"/*", b"*/", false);
            out.push(i, end, S_COMMENT);
            i = end;
            continue;
        }
        if scss && bytes[i..].starts_with(b"//") {
            let end = find_line_end(bytes, i);
            out.push(i, end, S_COMMENT);
            i = end;
            continue;
        }
        if matches!(b, b'"' | b'\'') {
            i = scan_quoted_string(text, i, b, false, true, false, S_STRING, out);
            continue;
        }
        if b == b'@' {
            let start = i;
            i += 1;
            while i < len && (bytes[i].is_ascii_alphanumeric() || matches!(bytes[i], b'-' | b'_')) {
                i += 1;
            }
            out.push(start, i, S_KEYWORD);
            continue;
        }
        if b == b'!' {
            let start = i;
            i += 1;
            while i < len && bytes[i].is_ascii_alphabetic() {
                i += 1;
            }
            out.push(start, i, S_KEYWORD);
            continue;
        }
        if b == b'$' && scss {
            let start = i;
            i += 1;
            while i < len && (bytes[i].is_ascii_alphanumeric() || matches!(bytes[i], b'-' | b'_')) {
                i += 1;
            }
            out.push(start, i, S_VARIABLE);
            continue;
        }
        if b == b'#' && i + 1 < len && (bytes[i + 1].is_ascii_alphanumeric() || bytes[i + 1] == b'-')
        {
            let start = i;
            i += 1;
            while i < len && (bytes[i].is_ascii_alphanumeric() || matches!(bytes[i], b'-' | b'_')) {
                i += 1;
            }
            let hex = &bytes[start + 1..i];
            let is_color = matches!(hex.len(), 3 | 4 | 6 | 8)
                && hex.iter().all(u8::is_ascii_hexdigit);
            out.push(start, i, if is_color { S_CONSTANT } else { S_FUNCTION });
            continue;
        }
        if b == b'.' && i + 1 < len && (bytes[i + 1].is_ascii_alphabetic() || matches!(bytes[i + 1], b'_' | b'-')) {
            let start = i;
            i += 1;
            while i < len && (bytes[i].is_ascii_alphanumeric() || matches!(bytes[i], b'-' | b'_')) {
                i += 1;
            }
            out.push(start, i, S_TYPE);
            continue;
        }
        if b.is_ascii_digit()
            || (b == b'.' && i + 1 < len && bytes[i + 1].is_ascii_digit())
            || (b == b'-' && i + 1 < len && bytes[i + 1].is_ascii_digit())
        {
            let start = i;
            if matches!(b, b'-' | b'.') {
                i += 1;
            }
            while i < len && (bytes[i].is_ascii_digit() || bytes[i] == b'.') {
                i += 1;
            }
            while i < len && (bytes[i].is_ascii_alphabetic() || bytes[i] == b'%') {
                i += 1;
            }
            out.push(start, i, S_NUMBER);
            continue;
        }
        if b == b'-' && i + 1 < len && bytes[i + 1] == b'-' {
            let start = i;
            i += 2;
            while i < len && (bytes[i].is_ascii_alphanumeric() || matches!(bytes[i], b'-' | b'_')) {
                i += 1;
            }
            out.push(start, i, S_VARIABLE);
            continue;
        }
        if b.is_ascii_alphabetic() || b == b'_' {
            let start = i;
            while i < len && (bytes[i].is_ascii_alphanumeric() || matches!(bytes[i], b'-' | b'_')) {
                i += 1;
            }
            if next_non_ws(bytes, i) == Some(b'(') {
                out.push(start, i, S_FUNCTION);
            } else if brace_depth > 0 && next_non_ws(bytes, i) == Some(b':') {
                out.push(start, i, S_VARIABLE);
            } else if brace_depth == 0 {
                out.push(start, i, S_KEYWORD);
            }
            continue;
        }
        match b {
            b'{' => {
                brace_depth += 1;
                out.push(i, i + 1, S_PUNCTUATION);
                i += 1;
            }
            b'}' => {
                brace_depth = brace_depth.saturating_sub(1);
                out.push(i, i + 1, S_PUNCTUATION);
                i += 1;
            }
            b':' | b';' | b',' | b'(' | b')' | b'[' | b']' => {
                out.push(i, i + 1, S_PUNCTUATION);
                i += 1;
            }
            b'>' | b'+' | b'~' | b'*' | b'=' => {
                out.push(i, i + 1, S_OPERATOR);
                i += 1;
            }
            _ => i += next_char_len(text, i),
        }
    }
}

fn lex_markdown(text: &str, out: &mut Emitter<'_>, depth: u8) {
    let bytes = text.as_bytes();
    let len = bytes.len();
    let mut offset = 0;

    // Optional YAML frontmatter at byte 0.
    if text.starts_with("---\n") || text.starts_with("---\r\n") {
        let first_end = find_line_end(bytes, 0);
        let mut search = (first_end + 1).min(len);
        let mut close_start = None;
        while search < len {
            let line_end = find_line_end(bytes, search);
            let line = text[search..line_end].trim_end_matches('\r');
            if line == "---" {
                close_start = Some((search, line_end));
                break;
            }
            search = (line_end + 1).min(len);
        }
        if let Some((fm_end, close_end)) = close_start {
            out.push(0, first_end, S_KEYWORD);
            let body_start = (first_end + 1).min(len);
            if body_start < fm_end {
                let prev_base = out.base;
                out.base = prev_base + body_start;
                lex_yaml(&text[body_start..fm_end], out);
                out.base = prev_base;
            }
            out.push(fm_end, close_end, S_KEYWORD);
            offset = (close_end + 1).min(len);
        }
    }

    while offset < len {
        let line_end = find_line_end(bytes, offset);
        let line = text[offset..line_end].trim_end_matches('\r');
        let trimmed = line.trim_start_matches(' ');
        let indent = line.len() - trimmed.len();
        let pos = offset + indent;

        // Fenced code block (``` or ~~~).
        if indent <= 3
            && let Some(&marker @ (b'`' | b'~')) = trimmed.as_bytes().first()
        {
            let width = trimmed.bytes().take_while(|&b| b == marker).count();
            if width >= 3 {
                out.push(pos, pos + width, S_PUNCTUATION);
                let info = trimmed[width..].trim();
                let lang_token = info.split_whitespace().next().unwrap_or("");
                if !lang_token.is_empty()
                    && let Some(rel) = trimmed[width..].find(lang_token)
                {
                    let ls = pos + width + rel;
                    out.push(ls, ls + lang_token.len(), S_KEYWORD);
                }
                let body_start = (line_end + 1).min(len);
                let mut scan = body_start;
                let mut close = None;
                while scan < len {
                    let le = find_line_end(bytes, scan);
                    let l = text[scan..le].trim_end_matches('\r').trim_start_matches(' ');
                    if l.bytes().take_while(|&b| b == marker).count() >= width
                        && l.bytes().all(|b| b == marker || b == b' ' || b == b'\t')
                    {
                        close = Some((scan, le));
                        break;
                    }
                    scan = (le + 1).min(len);
                }
                let body_end = close.map_or(len, |(s, _)| s);
                if body_start < body_end {
                    if depth == 0
                        && let Some(lang) = detect_token(lang_token)
                        && lang != Lang::Markdown
                    {
                        let prev_base = out.base;
                        out.base = prev_base + body_start;
                        lex_lang(lang, &text[body_start..body_end], out, depth + 1);
                        out.base = prev_base;
                    } else {
                        out.push(body_start, body_end, S_STRING);
                    }
                }
                if let Some((cs, ce)) = close {
                    out.push(cs, ce, S_PUNCTUATION);
                    offset = (ce + 1).min(len);
                } else {
                    offset = len;
                }
                continue;
            }
        }

        // ATX heading (`# ...`).
        if indent <= 3 && trimmed.starts_with('#') {
            let hashes = trimmed.bytes().take_while(|&b| b == b'#').count();
            if hashes <= 6 && trimmed.as_bytes().get(hashes).is_none_or(|&b| b == b' ' || b == b'\t') {
                out.push(pos, line_end, S_TITLE);
                offset = (line_end + 1).min(len);
                continue;
            }
        }

        // Horizontal rule.
        if indent <= 3
            && let Some(&c @ (b'-' | b'*' | b'_')) = trimmed.as_bytes().first()
            && trimmed.bytes().filter(|&b| b == c).count() >= 3
            && trimmed.bytes().all(|b| b == c || b == b' ' || b == b'\t')
        {
            out.push(pos, line_end, S_PUNCTUATION);
            offset = (line_end + 1).min(len);
            continue;
        }

        // Blockquote / list marker prefix, then inline scan.
        let mut inline_start = pos;
        if trimmed.starts_with('>') {
            out.push(pos, pos + 1, S_PUNCTUATION);
            inline_start = pos + 1;
        } else if matches!(trimmed.as_bytes().first(), Some(b'-' | b'*' | b'+'))
            && matches!(trimmed.as_bytes().get(1), Some(b' ' | b'\t'))
        {
            out.push(pos, pos + 1, S_PUNCTUATION);
            inline_start = pos + 2;
        } else {
            let digits = trimmed.bytes().take_while(u8::is_ascii_digit).count();
            if digits > 0
                && matches!(trimmed.as_bytes().get(digits), Some(b'.' | b')'))
                && matches!(trimmed.as_bytes().get(digits + 1), Some(b' ' | b'\t'))
            {
                out.push(pos, pos + digits + 1, S_PUNCTUATION);
                inline_start = pos + digits + 2;
            }
        }

        lex_markdown_inline(text, inline_start, line_end, out);
        offset = (line_end + 1).min(len);
    }
}

fn lex_markdown_inline(text: &str, start: usize, end: usize, out: &mut Emitter<'_>) {
    let bytes = text.as_bytes();
    let mut i = start;
    while i < end {
        let b = bytes[i];
        if b == b'\\' && i + 1 < end && bytes[i + 1].is_ascii_punctuation() {
            out.push(i, i + 2, S_ESCAPE);
            i += 2;
            continue;
        }
        if b == b'`' {
            let ticks = bytes[i..end].iter().take_while(|&&c| c == b'`').count();
            let mut j = i + ticks;
            let mut found = None;
            while j + ticks <= end {
                if bytes[j..].starts_with(&bytes[i..i + ticks])
                    && bytes.get(j + ticks) != Some(&b'`')
                {
                    found = Some(j + ticks);
                    break;
                }
                j += 1;
            }
            if let Some(close) = found {
                out.push(i, close, S_STRING);
                i = close;
                continue;
            }
            i += ticks;
            continue;
        }
        if b == b'[' {
            // Link `[text](url)`.
            let mut j = i + 1;
            while j < end && !matches!(bytes[j], b']' | b'[') {
                j += next_char_len(text, j);
            }
            if j + 1 < end && bytes[j] == b']' && bytes[j + 1] == b'(' {
                let mut k = j + 2;
                while k < end && bytes[k] != b')' {
                    k += next_char_len(text, k);
                }
                if k < end && bytes[k] == b')' {
                    out.push(i, i + 1, S_PUNCTUATION);
                    out.push(i + 1, j, S_FUNCTION);
                    out.push(j, j + 2, S_PUNCTUATION);
                    out.push(j + 2, k, S_STRING);
                    out.push(k, k + 1, S_PUNCTUATION);
                    i = k + 1;
                    continue;
                }
            }
        }
        if matches!(b, b'*' | b'_') && i + 1 < end && bytes[i + 1] == b {
            let mut j = i + 2;
            let mut found = None;
            while j + 1 < end {
                if bytes[j] == b && bytes[j + 1] == b {
                    found = Some(j + 2);
                    break;
                }
                j += next_char_len(text, j);
            }
            if let Some(close) = found {
                out.push(i, close, S_CONSTANT);
                i = close;
                continue;
            }
        }
        i += next_char_len(text, i);
    }
}

fn lex_dockerfile(text: &str, out: &mut Emitter<'_>) {
    let bytes = text.as_bytes();
    let len = bytes.len();
    let mut offset = 0;
    while offset < len {
        let line_end = find_line_end(bytes, offset);
        let mut i = offset;
        while i < line_end && matches!(bytes[i], b' ' | b'\t') {
            i += 1;
        }
        if i >= line_end {
            offset = (line_end + 1).min(len);
            continue;
        }
        if bytes[i] == b'#' {
            out.push(i, line_end, S_COMMENT);
            offset = (line_end + 1).min(len);
            continue;
        }
        if bytes[i].is_ascii_alphabetic() {
            let start = i;
            while i < line_end && bytes[i].is_ascii_alphabetic() {
                i += 1;
            }
            let mut buf = [0u8; 32];
            if let Some(lower) = lower_ascii(&text[start..i], &mut buf)
                && KW_DOCKERFILE.binary_search(&lower).is_ok()
            {
                out.push(start, i, S_KEYWORD);
            }
        }
        while i < line_end {
            match bytes[i] {
                b' ' | b'\t' | b'\r' => i += 1,
                b'"' => {
                    i = scan_quoted_string(&text[..line_end], i, b'"', false, true, false, S_STRING, out)
                }
                b'\'' => {
                    i = scan_quoted_string(
                        &text[..line_end],
                        i,
                        b'\'',
                        false,
                        false,
                        false,
                        S_STRING,
                        out,
                    )
                }
                b'$' => {
                    let end = scan_shell_var(&text[..line_end], i);
                    out.push(i, end, S_VARIABLE);
                    i = end;
                }
                b'-' if i + 1 < line_end && bytes[i + 1] == b'-' => {
                    let start = i;
                    while i < line_end && !matches!(bytes[i], b' ' | b'\t' | b'=') {
                        i += next_char_len(text, i);
                    }
                    out.push(start, i, S_CONSTANT);
                }
                b'=' => {
                    out.push(i, i + 1, S_OPERATOR);
                    i += 1;
                }
                b if b.is_ascii_digit() => {
                    let end = scan_number(&bytes[..line_end], i);
                    out.push(i, end, S_NUMBER);
                    i = end;
                }
                b if is_ident_start_byte(b) => {
                    let end = scan_ident(&text[..line_end], i, false);
                    if text[i..end].eq_ignore_ascii_case("as") {
                        out.push(i, end, S_KEYWORD);
                    }
                    i = end;
                }
                _ => i += next_char_len(text, i),
            }
        }
        offset = (line_end + 1).min(len);
    }
}

fn lex_makefile(text: &str, out: &mut Emitter<'_>) {
    let bytes = text.as_bytes();
    let len = bytes.len();
    let mut offset = 0;
    while offset < len {
        let line_end = find_line_end(bytes, offset);
        let recipe = bytes[offset] == b'\t';
        let mut i = offset;
        while i < line_end && matches!(bytes[i], b' ' | b'\t') {
            i += 1;
        }
        if i >= line_end {
            offset = (line_end + 1).min(len);
            continue;
        }
        if bytes[i] == b'#' {
            out.push(i, line_end, S_COMMENT);
            offset = (line_end + 1).min(len);
            continue;
        }
        if !recipe && i == offset {
            // Check for target `name:` or assignment `VAR := val` or directive.
            let word_end = {
                let mut j = i;
                while j < line_end && !matches!(bytes[j], b' ' | b'\t' | b':' | b'=' | b'?' | b'+') {
                    j += next_char_len(text, j);
                }
                j
            };
            let word = &text[i..word_end];
            if matches!(
                word,
                "include"
                    | "-include"
                    | "sinclude"
                    | "ifeq"
                    | "ifneq"
                    | "ifdef"
                    | "ifndef"
                    | "else"
                    | "endif"
                    | "define"
                    | "endef"
                    | "export"
                    | "unexport"
                    | "override"
                    | "vpath"
                    | ".PHONY"
                    | ".DEFAULT"
                    | ".SUFFIXES"
            ) {
                out.push(i, word_end, S_KEYWORD);
                i = word_end;
            } else if let Some(next) = next_non_ws(&bytes[..line_end], word_end)
                && matches!(next, b':' | b'=' | b'?' | b'+')
            {
                let mut op = word_end;
                while op < line_end && matches!(bytes[op], b' ' | b'\t') {
                    op += 1;
                }
                if bytes[op] == b':' && bytes.get(op + 1) != Some(&b'=') {
                    out.push(i, word_end, S_FUNCTION);
                    out.push(op, op + 1, S_PUNCTUATION);
                    i = op + 1;
                } else {
                    out.push(i, word_end, S_VARIABLE);
                    let mut op_end = op + 1;
                    while op_end < line_end && matches!(bytes[op_end], b':' | b'=') {
                        op_end += 1;
                    }
                    out.push(op, op_end, S_OPERATOR);
                    i = op_end;
                }
            }
        }
        while i < line_end {
            match bytes[i] {
                b'#' => {
                    out.push(i, line_end, S_COMMENT);
                    break;
                }
                b'$' => {
                    let start = i;
                    if i + 1 < line_end && matches!(bytes[i + 1], b'(' | b'{') {
                        let close = if bytes[i + 1] == b'(' { b')' } else { b'}' };
                        i += 2;
                        while i < line_end && bytes[i] != close {
                            i += next_char_len(text, i);
                        }
                        if i < line_end {
                            i += 1;
                        }
                    } else if i + 1 < line_end {
                        i += 1 + next_char_len(text, i + 1);
                    } else {
                        i += 1;
                    }
                    out.push(start, i, S_VARIABLE);
                }
                b'"' => {
                    i = scan_quoted_string(&text[..line_end], i, b'"', false, true, false, S_STRING, out)
                }
                b'\'' => {
                    i = scan_quoted_string(
                        &text[..line_end],
                        i,
                        b'\'',
                        false,
                        false,
                        false,
                        S_STRING,
                        out,
                    )
                }
                _ => i += next_char_len(text, i),
            }
        }
        offset = (line_end + 1).min(len);
    }
}

fn lex_diff(text: &str, out: &mut Emitter<'_>) {
    let bytes = text.as_bytes();
    let len = bytes.len();
    let mut offset = 0;
    while offset < len {
        let line_end = find_line_end(bytes, offset);
        let line = &text[offset..line_end];
        if line.starts_with("@@") {
            if let Some(rel) = line[2..].find("@@") {
                let header_end = offset + 2 + rel + 2;
                out.push(offset, header_end, S_TITLE);
                if header_end < line_end {
                    out.push(header_end, line_end, S_COMMENT);
                }
            } else {
                out.push(offset, line_end, S_TITLE);
            }
        } else if line.starts_with("diff ")
            || line.starts_with("index ")
            || line.starts_with("--- ")
            || line.starts_with("+++ ")
            || line.starts_with("old mode ")
            || line.starts_with("new mode ")
            || line.starts_with("deleted file ")
            || line.starts_with("new file ")
            || line.starts_with("rename ")
            || line.starts_with("Binary files ")
        {
            out.push(offset, line_end, S_KEYWORD);
        } else if line.starts_with('+') {
            out.push(offset, line_end, S_STRING);
        } else if line.starts_with('-') {
            out.push(offset, line_end, S_KEYWORD);
        }
        offset = (line_end + 1).min(len);
    }
}

fn lex_ini(text: &str, out: &mut Emitter<'_>) {
    let bytes = text.as_bytes();
    let len = bytes.len();
    let mut offset = 0;
    while offset < len {
        let line_end = find_line_end(bytes, offset);
        let mut i = offset;
        while i < line_end && matches!(bytes[i], b' ' | b'\t') {
            i += 1;
        }
        if i >= line_end {
            offset = (line_end + 1).min(len);
            continue;
        }
        if matches!(bytes[i], b'#' | b';') {
            out.push(i, line_end, S_COMMENT);
        } else if bytes[i] == b'[' {
            out.push(i, line_end, S_TITLE);
        } else if let Some(eq_rel) = bytes[i..line_end].iter().position(|&b| b == b'=') {
            let eq = i + eq_rel;
            let key_end = text[i..eq].trim_end().len() + i;
            out.push(i, key_end, S_VARIABLE);
            out.push(eq, eq + 1, S_OPERATOR);
            let mut v = eq + 1;
            while v < line_end && matches!(bytes[v], b' ' | b'\t') {
                v += 1;
            }
            if v < line_end {
                if matches!(bytes[v], b'"' | b'\'') {
                    scan_quoted_string(
                        &text[..line_end],
                        v,
                        bytes[v],
                        false,
                        bytes[v] == b'"',
                        false,
                        S_STRING,
                        out,
                    );
                } else {
                    let val_end = text[v..line_end].trim_end().len() + v;
                    out.push(v, val_end, classify_yaml_scalar(&text[v..val_end]));
                }
            }
        }
        offset = (line_end + 1).min(len);
    }
}

// Color macro invocations as a function and an operator. Ignore macros
// shown in a quoted string or as part of a comment.
#[allow(dead_code)]
pub(super) fn rust_macros(text: &str) -> Spans {
    let bytes = text.as_bytes();
    let len = bytes.len();
    let mut result = Vec::new();
    let mut i = 0;
    while i < len {
        let b = bytes[i];
        if bytes[i..].starts_with(b"//") {
            i = find_line_end(bytes, i);
            continue;
        }
        if bytes[i..].starts_with(b"/*") {
            i = scan_block_comment(bytes, i, b"/*", b"*/", true);
            continue;
        }
        if let Some(end) = scan_rust_raw_string(bytes, i) {
            i = end;
            continue;
        }
        if b == b'"' {
            i += 1;
            while i < len {
                match bytes[i] {
                    b'\\' => i = scan_escape(text, i),
                    b'"' => {
                        i += 1;
                        break;
                    }
                    _ => i += next_char_len(text, i),
                }
            }
            continue;
        }
        if b == b'\'' {
            if i + 2 < len && bytes[i + 1] == b'\\' {
                let esc = scan_escape(text, i + 1);
                if esc < len && bytes[esc] == b'\'' {
                    i = esc + 1;
                    continue;
                }
            } else if i + 1 < len && !matches!(bytes[i + 1], b'\'' | b'\n' | b'\r') {
                let close = i + 1 + next_char_len(text, i + 1);
                if close < len && bytes[close] == b'\'' {
                    i = close + 1;
                    continue;
                }
            }
            i += 1;
            continue;
        }
        if is_ident_start_byte(b)
            || (b >= 0x80
                && text[i..]
                    .chars()
                    .next()
                    .is_some_and(|c| c.is_alphabetic() || c == '_'))
        {
            let end = scan_ident(text, i, false);
            if end < len
                && bytes[end] == b'!'
                && bytes.get(end + 1) != Some(&b'=')
                && matches!(next_non_ws(bytes, end + 1), Some(b'(' | b'{' | b'['))
            {
                result.push((i..end, S_FUNCTION));
                result.push((end..end + 1, S_OPERATOR));
                i = end + 1;
                continue;
            }
            i = end;
            continue;
        }
        i += next_char_len(text, i);
    }
    result
}

// ============================================================================
// Sorted language keyword, constant, special variable, and built-in type tables
// (All arrays MUST remain strictly sorted in ASCII lexicographical order.)
// ============================================================================

const KW_SHELL: &[&str] = &[
    "alias", "bg", "break", "builtin", "case", "cd", "command", "continue", "declare", "do",
    "done", "echo", "elif", "else", "esac", "eval", "exec", "exit", "export", "fg", "fi", "for",
    "function", "if", "in", "jobs", "kill", "let", "local", "printf", "pwd", "read", "readonly",
    "return", "select", "set", "shift", "source", "test", "then", "time", "trap", "type",
    "typeset", "ulimit", "umask", "unalias", "unset", "until", "wait", "while",
];

const KW_POWERSHELL: &[&str] = &[
    "begin", "break", "catch", "class", "continue", "data", "do", "dynamicparam", "else",
    "elseif", "end", "enum", "exit", "filter", "finally", "for", "foreach", "from", "function",
    "hidden", "if", "in", "param", "process", "return", "static", "switch", "throw", "trap",
    "try", "until", "using", "var", "while", "workflow",
];

const KW_DOCKERFILE: &[&str] = &[
    "add",
    "arg",
    "cmd",
    "copy",
    "entrypoint",
    "env",
    "expose",
    "from",
    "healthcheck",
    "label",
    "maintainer",
    "onbuild",
    "run",
    "shell",
    "stopsignal",
    "user",
    "volume",
    "workdir",
];

const SPEC_RUST: CodeSpec = CodeSpec {
    line_comment: Some(b"//"),
    alt_line_comment: None,
    block_comment: Some((b"/*", b"*/")),
    nested_block_comment: true,
    single_quote_strings: false,
    char_literals: true,
    rust_mode: true,
    triple_quotes: false,
    backtick_strings: false,
    backtick_interpolation: false,
    python_strings: false,
    c_preprocessor: false,
    at_decorators: false,
    dollar_vars: false,
    allow_dollar_ident: false,
    ruby_sigils: false,
    elixir_atoms: false,
    sql_mode: false,
    case_insensitive: false,
    keywords: &[
        "as",
        "async",
        "await",
        "break",
        "const",
        "continue",
        "crate",
        "dyn",
        "else",
        "enum",
        "extern",
        "fn",
        "for",
        "if",
        "impl",
        "in",
        "let",
        "loop",
        "macro_rules",
        "match",
        "mod",
        "move",
        "mut",
        "pub",
        "ref",
        "return",
        "static",
        "struct",
        "trait",
        "type",
        "union",
        "unsafe",
        "use",
        "where",
        "while",
        "yield",
    ],
    constants: &["false", "true"],
    special_vars: &["self", "super"],
    builtin_types: &[
        "Arc", "Box", "Cow", "HashMap", "HashSet", "Option", "Path", "PathBuf", "Pin", "Rc",
        "Result", "Self", "String", "Vec", "bool", "char", "f32", "f64", "i128", "i16", "i32",
        "i64", "i8", "isize", "str", "u128", "u16", "u32", "u64", "u8", "usize",
    ],
};

const SPEC_TS: CodeSpec = CodeSpec {
    line_comment: Some(b"//"),
    alt_line_comment: None,
    block_comment: Some((b"/*", b"*/")),
    nested_block_comment: false,
    single_quote_strings: true,
    char_literals: false,
    rust_mode: false,
    triple_quotes: false,
    backtick_strings: true,
    backtick_interpolation: true,
    python_strings: false,
    c_preprocessor: false,
    at_decorators: true,
    dollar_vars: false,
    allow_dollar_ident: true,
    ruby_sigils: false,
    elixir_atoms: false,
    sql_mode: false,
    case_insensitive: false,
    keywords: &[
        "abstract",
        "as",
        "asserts",
        "async",
        "await",
        "break",
        "case",
        "catch",
        "class",
        "const",
        "continue",
        "debugger",
        "declare",
        "default",
        "delete",
        "do",
        "else",
        "enum",
        "export",
        "extends",
        "finally",
        "for",
        "from",
        "function",
        "get",
        "if",
        "implements",
        "import",
        "in",
        "infer",
        "instanceof",
        "interface",
        "is",
        "keyof",
        "let",
        "module",
        "namespace",
        "new",
        "of",
        "override",
        "package",
        "private",
        "protected",
        "public",
        "readonly",
        "return",
        "satisfies",
        "set",
        "static",
        "switch",
        "throw",
        "try",
        "type",
        "typeof",
        "using",
        "var",
        "void",
        "while",
        "with",
        "yield",
    ],
    constants: &["Infinity", "NaN", "false", "null", "true", "undefined"],
    special_vars: &["arguments", "globalThis", "super", "this"],
    builtin_types: &[
        "Array", "BigInt", "Boolean", "Date", "Error", "Function", "Map", "Number", "Object",
        "Promise", "Record", "RegExp", "Set", "String", "Symbol", "WeakMap", "WeakSet", "any",
        "bigint", "boolean", "never", "number", "object", "string", "symbol", "unknown",
    ],
};

const SPEC_JS: CodeSpec = CodeSpec {
    keywords: &[
        "as",
        "async",
        "await",
        "break",
        "case",
        "catch",
        "class",
        "const",
        "continue",
        "debugger",
        "default",
        "delete",
        "do",
        "else",
        "export",
        "extends",
        "finally",
        "for",
        "from",
        "function",
        "get",
        "if",
        "import",
        "in",
        "instanceof",
        "let",
        "new",
        "of",
        "return",
        "set",
        "static",
        "switch",
        "throw",
        "try",
        "typeof",
        "var",
        "void",
        "while",
        "with",
        "yield",
    ],
    ..SPEC_TS
};

const SPEC_PYTHON: CodeSpec = CodeSpec {
    line_comment: Some(b"#"),
    alt_line_comment: None,
    block_comment: None,
    nested_block_comment: false,
    single_quote_strings: true,
    char_literals: false,
    rust_mode: false,
    triple_quotes: true,
    backtick_strings: false,
    backtick_interpolation: false,
    python_strings: true,
    c_preprocessor: false,
    at_decorators: true,
    dollar_vars: false,
    allow_dollar_ident: false,
    ruby_sigils: false,
    elixir_atoms: false,
    sql_mode: false,
    case_insensitive: false,
    keywords: &[
        "and", "as", "assert", "async", "await", "break", "case", "class", "continue", "def",
        "del", "elif", "else", "except", "finally", "for", "from", "global", "if", "import", "in",
        "is", "lambda", "match", "nonlocal", "not", "or", "pass", "raise", "return", "try", "type",
        "while", "with", "yield",
    ],
    constants: &["Ellipsis", "False", "None", "NotImplemented", "True"],
    special_vars: &["cls", "self", "super"],
    builtin_types: &[
        "Any",
        "Callable",
        "Dict",
        "Iterable",
        "Iterator",
        "List",
        "Mapping",
        "Optional",
        "Sequence",
        "Set",
        "Tuple",
        "Type",
        "Union",
        "bool",
        "bytearray",
        "bytes",
        "complex",
        "dict",
        "float",
        "frozenset",
        "int",
        "list",
        "memoryview",
        "object",
        "range",
        "set",
        "slice",
        "str",
        "tuple",
    ],
};

const SPEC_GO: CodeSpec = CodeSpec {
    line_comment: Some(b"//"),
    alt_line_comment: None,
    block_comment: Some((b"/*", b"*/")),
    nested_block_comment: false,
    single_quote_strings: false,
    char_literals: true,
    rust_mode: false,
    triple_quotes: false,
    backtick_strings: true,
    backtick_interpolation: false,
    python_strings: false,
    c_preprocessor: false,
    at_decorators: false,
    dollar_vars: false,
    allow_dollar_ident: false,
    ruby_sigils: false,
    elixir_atoms: false,
    sql_mode: false,
    case_insensitive: false,
    keywords: &[
        "break",
        "case",
        "chan",
        "const",
        "continue",
        "default",
        "defer",
        "else",
        "fallthrough",
        "for",
        "func",
        "go",
        "goto",
        "if",
        "import",
        "interface",
        "map",
        "package",
        "range",
        "return",
        "select",
        "struct",
        "switch",
        "type",
        "var",
    ],
    constants: &["false", "iota", "nil", "true"],
    special_vars: &[],
    builtin_types: &[
        "any",
        "bool",
        "byte",
        "comparable",
        "complex128",
        "complex64",
        "error",
        "float32",
        "float64",
        "int",
        "int16",
        "int32",
        "int64",
        "int8",
        "rune",
        "string",
        "uint",
        "uint16",
        "uint32",
        "uint64",
        "uint8",
        "uintptr",
    ],
};

const SPEC_C: CodeSpec = CodeSpec {
    line_comment: Some(b"//"),
    alt_line_comment: None,
    block_comment: Some((b"/*", b"*/")),
    nested_block_comment: false,
    single_quote_strings: false,
    char_literals: true,
    rust_mode: false,
    triple_quotes: false,
    backtick_strings: false,
    backtick_interpolation: false,
    python_strings: false,
    c_preprocessor: true,
    at_decorators: false,
    dollar_vars: false,
    allow_dollar_ident: false,
    ruby_sigils: false,
    elixir_atoms: false,
    sql_mode: false,
    case_insensitive: false,
    keywords: &[
        "auto", "break", "case", "const", "continue", "default", "do", "else", "enum", "extern",
        "for", "goto", "if", "inline", "register", "restrict", "return", "sizeof", "static",
        "struct", "switch", "typedef", "union", "volatile", "while",
    ],
    constants: &["FALSE", "NULL", "TRUE", "false", "true"],
    special_vars: &[],
    builtin_types: &[
        "bool",
        "char",
        "double",
        "float",
        "int",
        "int16_t",
        "int32_t",
        "int64_t",
        "int8_t",
        "intptr_t",
        "long",
        "ptrdiff_t",
        "short",
        "signed",
        "size_t",
        "ssize_t",
        "uint16_t",
        "uint32_t",
        "uint64_t",
        "uint8_t",
        "uintptr_t",
        "unsigned",
        "void",
    ],
};

const SPEC_CPP: CodeSpec = CodeSpec {
    at_decorators: true,
    keywords: &[
        "alignas",
        "alignof",
        "and",
        "asm",
        "auto",
        "break",
        "case",
        "catch",
        "class",
        "co_await",
        "co_return",
        "co_yield",
        "concept",
        "const",
        "const_cast",
        "consteval",
        "constexpr",
        "constinit",
        "continue",
        "decltype",
        "default",
        "delete",
        "do",
        "dynamic_cast",
        "else",
        "enum",
        "explicit",
        "export",
        "extern",
        "final",
        "for",
        "friend",
        "goto",
        "if",
        "inline",
        "mutable",
        "namespace",
        "new",
        "noexcept",
        "operator",
        "or",
        "override",
        "private",
        "protected",
        "public",
        "register",
        "reinterpret_cast",
        "requires",
        "restrict",
        "return",
        "sizeof",
        "static",
        "static_assert",
        "static_cast",
        "struct",
        "switch",
        "template",
        "thread_local",
        "throw",
        "try",
        "typedef",
        "typeid",
        "typename",
        "union",
        "using",
        "virtual",
        "volatile",
        "while",
    ],
    constants: &[
        "FALSE", "NO", "NULL", "TRUE", "YES", "false", "nil", "nullptr", "true",
    ],
    special_vars: &["self", "super", "this"],
    builtin_types: &[
        "BOOL",
        "NSArray",
        "NSDictionary",
        "NSInteger",
        "NSObject",
        "NSString",
        "NSUInteger",
        "bool",
        "char",
        "char16_t",
        "char32_t",
        "char8_t",
        "double",
        "float",
        "id",
        "int",
        "int16_t",
        "int32_t",
        "int64_t",
        "int8_t",
        "intptr_t",
        "long",
        "ptrdiff_t",
        "short",
        "signed",
        "size_t",
        "ssize_t",
        "uint16_t",
        "uint32_t",
        "uint64_t",
        "uint8_t",
        "uintptr_t",
        "unsigned",
        "void",
        "wchar_t",
    ],
    ..SPEC_C
};

const SPEC_JAVA: CodeSpec = CodeSpec {
    line_comment: Some(b"//"),
    alt_line_comment: None,
    block_comment: Some((b"/*", b"*/")),
    nested_block_comment: false,
    single_quote_strings: false,
    char_literals: true,
    rust_mode: false,
    triple_quotes: true,
    backtick_strings: false,
    backtick_interpolation: false,
    python_strings: false,
    c_preprocessor: false,
    at_decorators: true,
    dollar_vars: false,
    allow_dollar_ident: true,
    ruby_sigils: false,
    elixir_atoms: false,
    sql_mode: false,
    case_insensitive: false,
    keywords: &[
        "abstract",
        "assert",
        "break",
        "case",
        "catch",
        "class",
        "continue",
        "default",
        "do",
        "else",
        "enum",
        "extends",
        "final",
        "finally",
        "for",
        "if",
        "implements",
        "import",
        "instanceof",
        "interface",
        "native",
        "new",
        "non-sealed",
        "package",
        "permits",
        "private",
        "protected",
        "public",
        "record",
        "return",
        "sealed",
        "static",
        "strictfp",
        "switch",
        "synchronized",
        "throw",
        "throws",
        "transient",
        "try",
        "var",
        "volatile",
        "when",
        "while",
        "yield",
    ],
    constants: &["false", "null", "true"],
    special_vars: &["super", "this"],
    builtin_types: &[
        "Object", "String", "boolean", "byte", "char", "double", "float", "int", "long", "short",
        "void",
    ],
};

const SPEC_KOTLIN: CodeSpec = CodeSpec {
    nested_block_comment: true,
    keywords: &[
        "abstract",
        "actual",
        "annotation",
        "as",
        "break",
        "by",
        "catch",
        "class",
        "companion",
        "const",
        "constructor",
        "continue",
        "crossinline",
        "data",
        "do",
        "else",
        "enum",
        "expect",
        "external",
        "final",
        "finally",
        "for",
        "fun",
        "get",
        "if",
        "import",
        "in",
        "infix",
        "init",
        "inline",
        "inner",
        "interface",
        "internal",
        "is",
        "lateinit",
        "noinline",
        "object",
        "open",
        "operator",
        "out",
        "override",
        "package",
        "private",
        "protected",
        "public",
        "reified",
        "return",
        "sealed",
        "set",
        "suspend",
        "tailrec",
        "throw",
        "try",
        "typealias",
        "val",
        "var",
        "vararg",
        "when",
        "where",
        "while",
    ],
    constants: &["false", "null", "true"],
    special_vars: &["it", "super", "this"],
    builtin_types: &[
        "Any", "Boolean", "Byte", "Char", "Double", "Float", "Int", "List", "Long", "Map",
        "Nothing", "Set", "Short", "String", "Unit",
    ],
    ..SPEC_JAVA
};

const SPEC_CSHARP: CodeSpec = CodeSpec {
    c_preprocessor: true,
    keywords: &[
        "abstract",
        "as",
        "async",
        "await",
        "break",
        "case",
        "catch",
        "checked",
        "class",
        "const",
        "continue",
        "default",
        "delegate",
        "do",
        "else",
        "enum",
        "event",
        "explicit",
        "extern",
        "finally",
        "fixed",
        "for",
        "foreach",
        "get",
        "goto",
        "if",
        "implicit",
        "in",
        "init",
        "interface",
        "internal",
        "is",
        "lock",
        "namespace",
        "new",
        "operator",
        "out",
        "override",
        "params",
        "partial",
        "private",
        "protected",
        "public",
        "readonly",
        "record",
        "ref",
        "required",
        "return",
        "sealed",
        "set",
        "sizeof",
        "stackalloc",
        "static",
        "struct",
        "switch",
        "throw",
        "try",
        "typeof",
        "unchecked",
        "unsafe",
        "using",
        "var",
        "virtual",
        "volatile",
        "when",
        "where",
        "while",
        "with",
        "yield",
    ],
    constants: &["false", "null", "true"],
    special_vars: &["base", "this"],
    builtin_types: &[
        "bool", "byte", "char", "decimal", "double", "dynamic", "float", "int", "long", "nint",
        "nuint", "object", "sbyte", "short", "string", "uint", "ulong", "ushort", "void",
    ],
    ..SPEC_JAVA
};

const SPEC_SWIFT: CodeSpec = CodeSpec {
    nested_block_comment: true,
    char_literals: false,
    keywords: &[
        "actor",
        "any",
        "as",
        "associatedtype",
        "async",
        "await",
        "break",
        "case",
        "catch",
        "class",
        "continue",
        "convenience",
        "default",
        "defer",
        "deinit",
        "do",
        "dynamic",
        "else",
        "enum",
        "extension",
        "fallthrough",
        "fileprivate",
        "final",
        "for",
        "func",
        "get",
        "guard",
        "if",
        "import",
        "in",
        "indirect",
        "infix",
        "init",
        "inout",
        "internal",
        "is",
        "isolated",
        "lazy",
        "let",
        "mutating",
        "nonisolated",
        "nonmutating",
        "open",
        "operator",
        "optional",
        "override",
        "postfix",
        "prefix",
        "private",
        "protocol",
        "public",
        "repeat",
        "required",
        "rethrows",
        "return",
        "set",
        "some",
        "static",
        "struct",
        "subscript",
        "switch",
        "throw",
        "throws",
        "try",
        "typealias",
        "unowned",
        "var",
        "weak",
        "where",
        "while",
    ],
    constants: &["false", "nil", "true"],
    special_vars: &["Self", "self", "super"],
    builtin_types: &[
        "Any",
        "Array",
        "Bool",
        "Character",
        "Dictionary",
        "Double",
        "Float",
        "Int",
        "Int16",
        "Int32",
        "Int64",
        "Int8",
        "Optional",
        "Result",
        "Set",
        "String",
        "UInt",
        "UInt16",
        "UInt32",
        "UInt64",
        "UInt8",
        "Void",
    ],
    ..SPEC_JAVA
};

const SPEC_RUBY: CodeSpec = CodeSpec {
    line_comment: Some(b"#"),
    alt_line_comment: None,
    block_comment: None,
    nested_block_comment: false,
    single_quote_strings: true,
    char_literals: false,
    rust_mode: false,
    triple_quotes: false,
    backtick_strings: true,
    backtick_interpolation: false,
    python_strings: false,
    c_preprocessor: false,
    at_decorators: false,
    dollar_vars: false,
    allow_dollar_ident: false,
    ruby_sigils: true,
    elixir_atoms: false,
    sql_mode: false,
    case_insensitive: false,
    keywords: &[
        "BEGIN",
        "END",
        "alias",
        "and",
        "begin",
        "break",
        "case",
        "class",
        "def",
        "defined?",
        "do",
        "else",
        "elsif",
        "end",
        "ensure",
        "for",
        "if",
        "in",
        "module",
        "next",
        "not",
        "or",
        "private",
        "protected",
        "public",
        "raise",
        "redo",
        "require",
        "require_relative",
        "rescue",
        "retry",
        "return",
        "then",
        "undef",
        "unless",
        "until",
        "when",
        "while",
        "yield",
    ],
    constants: &["__ENCODING__", "__FILE__", "__LINE__", "false", "nil", "true"],
    special_vars: &["self", "super"],
    builtin_types: &[
        "Array", "Float", "Hash", "Integer", "Numeric", "Object", "Proc", "Range", "Regexp",
        "String", "Struct", "Symbol", "Time",
    ],
};

const SPEC_ELIXIR: CodeSpec = CodeSpec {
    line_comment: Some(b"#"),
    alt_line_comment: None,
    block_comment: None,
    nested_block_comment: false,
    single_quote_strings: true,
    char_literals: false,
    rust_mode: false,
    triple_quotes: true,
    backtick_strings: false,
    backtick_interpolation: false,
    python_strings: false,
    c_preprocessor: false,
    at_decorators: false,
    dollar_vars: false,
    allow_dollar_ident: false,
    ruby_sigils: false,
    elixir_atoms: true,
    sql_mode: false,
    case_insensitive: false,
    keywords: &[
        "after",
        "alias",
        "and",
        "case",
        "catch",
        "cond",
        "def",
        "defdelegate",
        "defexception",
        "defguard",
        "defguardp",
        "defimpl",
        "defmacro",
        "defmacrop",
        "defmodule",
        "defoverridable",
        "defp",
        "defprotocol",
        "defstruct",
        "do",
        "else",
        "end",
        "fn",
        "for",
        "if",
        "import",
        "in",
        "not",
        "or",
        "quote",
        "raise",
        "receive",
        "require",
        "rescue",
        "try",
        "unless",
        "unquote",
        "use",
        "when",
        "with",
    ],
    constants: &["false", "nil", "true"],
    special_vars: &["__CALLER__", "__DIR__", "__ENV__", "__MODULE__", "__STACKTRACE__"],
    builtin_types: &[
        "Atom", "Enum", "Float", "Function", "IO", "Integer", "Keyword", "List", "Map", "MapSet",
        "Module", "Process", "Range", "Regex", "Stream", "String", "Task", "Tuple",
    ],
};

const SPEC_PHP: CodeSpec = CodeSpec {
    line_comment: Some(b"//"),
    alt_line_comment: Some(b"#"),
    block_comment: Some((b"/*", b"*/")),
    nested_block_comment: false,
    single_quote_strings: true,
    char_literals: false,
    rust_mode: false,
    triple_quotes: false,
    backtick_strings: true,
    backtick_interpolation: false,
    python_strings: false,
    c_preprocessor: false,
    at_decorators: false,
    dollar_vars: true,
    allow_dollar_ident: false,
    ruby_sigils: false,
    elixir_atoms: false,
    sql_mode: false,
    case_insensitive: false,
    keywords: &[
        "abstract",
        "and",
        "as",
        "break",
        "callable",
        "case",
        "catch",
        "class",
        "clone",
        "const",
        "continue",
        "declare",
        "default",
        "do",
        "echo",
        "else",
        "elseif",
        "empty",
        "enddeclare",
        "endfor",
        "endforeach",
        "endif",
        "endswitch",
        "endwhile",
        "enum",
        "extends",
        "final",
        "finally",
        "fn",
        "for",
        "foreach",
        "function",
        "global",
        "goto",
        "if",
        "implements",
        "include",
        "include_once",
        "instanceof",
        "insteadof",
        "interface",
        "isset",
        "list",
        "match",
        "namespace",
        "new",
        "or",
        "print",
        "private",
        "protected",
        "public",
        "readonly",
        "require",
        "require_once",
        "return",
        "static",
        "switch",
        "throw",
        "trait",
        "try",
        "unset",
        "use",
        "var",
        "while",
        "xor",
        "yield",
    ],
    constants: &["FALSE", "NULL", "TRUE", "false", "null", "true"],
    special_vars: &["parent", "self", "static"],
    builtin_types: &[
        "array", "bool", "float", "int", "iterable", "mixed", "never", "object", "string", "void",
    ],
};

const SPEC_LUA: CodeSpec = CodeSpec {
    line_comment: Some(b"--"),
    alt_line_comment: None,
    block_comment: Some((b"--[[", b"]]")),
    nested_block_comment: false,
    single_quote_strings: true,
    char_literals: false,
    rust_mode: false,
    triple_quotes: false,
    backtick_strings: false,
    backtick_interpolation: false,
    python_strings: false,
    c_preprocessor: false,
    at_decorators: false,
    dollar_vars: false,
    allow_dollar_ident: false,
    ruby_sigils: false,
    elixir_atoms: false,
    sql_mode: false,
    case_insensitive: false,
    keywords: &[
        "and", "break", "do", "else", "elseif", "end", "for", "function", "goto", "if", "in",
        "local", "not", "or", "repeat", "return", "then", "until", "while",
    ],
    constants: &["false", "nil", "true"],
    special_vars: &["self"],
    builtin_types: &[],
};

const SPEC_SQL: CodeSpec = CodeSpec {
    line_comment: Some(b"--"),
    alt_line_comment: None,
    block_comment: Some((b"/*", b"*/")),
    nested_block_comment: false,
    single_quote_strings: true,
    char_literals: false,
    rust_mode: false,
    triple_quotes: false,
    backtick_strings: true,
    backtick_interpolation: false,
    python_strings: false,
    c_preprocessor: false,
    at_decorators: true,
    dollar_vars: true,
    allow_dollar_ident: false,
    ruby_sigils: false,
    elixir_atoms: false,
    sql_mode: true,
    case_insensitive: true,
    keywords: &[
        "add",
        "all",
        "alter",
        "and",
        "as",
        "asc",
        "begin",
        "between",
        "by",
        "cascade",
        "case",
        "check",
        "column",
        "commit",
        "conflict",
        "constraint",
        "create",
        "cross",
        "database",
        "default",
        "delete",
        "desc",
        "distinct",
        "do",
        "drop",
        "else",
        "end",
        "except",
        "exists",
        "explain",
        "foreign",
        "from",
        "full",
        "group",
        "having",
        "if",
        "ilike",
        "in",
        "index",
        "inner",
        "insert",
        "intersect",
        "into",
        "is",
        "join",
        "key",
        "left",
        "like",
        "limit",
        "not",
        "nothing",
        "offset",
        "on",
        "or",
        "order",
        "outer",
        "over",
        "partition",
        "pragma",
        "primary",
        "recursive",
        "references",
        "rename",
        "replace",
        "returning",
        "right",
        "rollback",
        "select",
        "set",
        "table",
        "temp",
        "temporary",
        "then",
        "to",
        "transaction",
        "trigger",
        "union",
        "unique",
        "update",
        "using",
        "values",
        "view",
        "when",
        "where",
        "window",
        "with",
    ],
    constants: &["current_date", "current_time", "current_timestamp", "false", "null", "true"],
    special_vars: &[],
    builtin_types: &[
        "bigint",
        "blob",
        "bool",
        "boolean",
        "bytea",
        "char",
        "date",
        "datetime",
        "decimal",
        "double",
        "float",
        "int",
        "integer",
        "json",
        "jsonb",
        "numeric",
        "real",
        "serial",
        "smallint",
        "text",
        "time",
        "timestamp",
        "timestamptz",
        "uuid",
        "varchar",
    ],
};

const SPEC_ZIG: CodeSpec = CodeSpec {
    line_comment: Some(b"//"),
    alt_line_comment: None,
    block_comment: None,
    nested_block_comment: false,
    single_quote_strings: false,
    char_literals: true,
    rust_mode: false,
    triple_quotes: false,
    backtick_strings: false,
    backtick_interpolation: false,
    python_strings: false,
    c_preprocessor: false,
    at_decorators: true,
    dollar_vars: false,
    allow_dollar_ident: false,
    ruby_sigils: false,
    elixir_atoms: false,
    sql_mode: false,
    case_insensitive: false,
    keywords: &[
        "addrspace",
        "align",
        "allowzero",
        "and",
        "anyframe",
        "asm",
        "async",
        "await",
        "break",
        "callconv",
        "catch",
        "comptime",
        "const",
        "continue",
        "defer",
        "else",
        "enum",
        "errdefer",
        "error",
        "export",
        "extern",
        "fn",
        "for",
        "if",
        "inline",
        "linksection",
        "noalias",
        "noinline",
        "nosuspend",
        "opaque",
        "or",
        "orelse",
        "packed",
        "pub",
        "resume",
        "return",
        "struct",
        "suspend",
        "switch",
        "test",
        "threadlocal",
        "try",
        "union",
        "unreachable",
        "var",
        "volatile",
        "while",
    ],
    constants: &["false", "null", "true", "undefined"],
    special_vars: &[],
    builtin_types: &[
        "anyerror", "anyopaque", "anytype", "bool", "c_int", "c_uint", "comptime_float",
        "comptime_int", "f128", "f16", "f32", "f64", "i128", "i16", "i32", "i64", "i8", "isize",
        "noreturn", "type", "u128", "u16", "u32", "u64", "u8", "usize", "void",
    ],
};

const SPEC_SCALA: CodeSpec = CodeSpec {
    nested_block_comment: true,
    keywords: &[
        "abstract",
        "case",
        "catch",
        "class",
        "def",
        "derives",
        "do",
        "else",
        "end",
        "enum",
        "export",
        "extends",
        "extension",
        "final",
        "finally",
        "for",
        "given",
        "if",
        "implicit",
        "import",
        "infix",
        "inline",
        "lazy",
        "match",
        "new",
        "object",
        "opaque",
        "open",
        "override",
        "package",
        "private",
        "protected",
        "return",
        "sealed",
        "then",
        "throw",
        "trait",
        "transparent",
        "try",
        "type",
        "using",
        "val",
        "var",
        "while",
        "with",
        "yield",
    ],
    constants: &["false", "null", "true"],
    special_vars: &["super", "this"],
    builtin_types: &[
        "Any", "AnyRef", "AnyVal", "Boolean", "Byte", "Char", "Double", "Float", "Int", "List",
        "Long", "Map", "Nothing", "Option", "Seq", "Set", "Short", "String", "Unit",
    ],
    ..SPEC_JAVA
};

const SPEC_HASKELL: CodeSpec = CodeSpec {
    line_comment: Some(b"--"),
    alt_line_comment: None,
    block_comment: Some((b"{-", b"-}")),
    nested_block_comment: true,
    single_quote_strings: false,
    char_literals: true,
    rust_mode: false,
    triple_quotes: false,
    backtick_strings: false,
    backtick_interpolation: false,
    python_strings: false,
    c_preprocessor: false,
    at_decorators: false,
    dollar_vars: false,
    allow_dollar_ident: false,
    ruby_sigils: false,
    elixir_atoms: false,
    sql_mode: false,
    case_insensitive: false,
    keywords: &[
        "as",
        "case",
        "class",
        "data",
        "default",
        "deriving",
        "do",
        "else",
        "family",
        "forall",
        "foreign",
        "hiding",
        "if",
        "import",
        "in",
        "infix",
        "infixl",
        "infixr",
        "instance",
        "let",
        "mdo",
        "module",
        "newtype",
        "of",
        "proc",
        "qualified",
        "rec",
        "then",
        "type",
        "where",
    ],
    constants: &["False", "Just", "Left", "Nothing", "Right", "True"],
    special_vars: &[],
    builtin_types: &[
        "Bool", "Char", "Double", "Either", "Float", "IO", "Int", "Integer", "Maybe", "Ordering",
        "String", "Word",
    ],
};

const SPEC_PROTO: CodeSpec = CodeSpec {
    line_comment: Some(b"//"),
    alt_line_comment: None,
    block_comment: Some((b"/*", b"*/")),
    nested_block_comment: false,
    single_quote_strings: true,
    char_literals: false,
    rust_mode: false,
    triple_quotes: false,
    backtick_strings: false,
    backtick_interpolation: false,
    python_strings: false,
    c_preprocessor: false,
    at_decorators: false,
    dollar_vars: false,
    allow_dollar_ident: false,
    ruby_sigils: false,
    elixir_atoms: false,
    sql_mode: false,
    case_insensitive: false,
    keywords: &[
        "edition",
        "enum",
        "extend",
        "extensions",
        "import",
        "map",
        "message",
        "oneof",
        "option",
        "optional",
        "package",
        "public",
        "repeated",
        "required",
        "reserved",
        "returns",
        "rpc",
        "service",
        "stream",
        "syntax",
        "to",
        "weak",
    ],
    constants: &["false", "true"],
    special_vars: &[],
    builtin_types: &[
        "bool", "bytes", "double", "fixed32", "fixed64", "float", "int32", "int64", "sfixed32",
        "sfixed64", "sint32", "sint64", "string", "uint32", "uint64",
    ],
};

const SPEC_GRAPHQL: CodeSpec = CodeSpec {
    line_comment: Some(b"#"),
    alt_line_comment: None,
    block_comment: None,
    nested_block_comment: false,
    single_quote_strings: false,
    char_literals: false,
    rust_mode: false,
    triple_quotes: true,
    backtick_strings: false,
    backtick_interpolation: false,
    python_strings: false,
    c_preprocessor: false,
    at_decorators: true,
    dollar_vars: true,
    allow_dollar_ident: false,
    ruby_sigils: false,
    elixir_atoms: false,
    sql_mode: false,
    case_insensitive: false,
    keywords: &[
        "directive",
        "enum",
        "extend",
        "fragment",
        "implements",
        "input",
        "interface",
        "mutation",
        "on",
        "query",
        "repeatable",
        "scalar",
        "schema",
        "subscription",
        "type",
        "union",
    ],
    constants: &["false", "null", "true"],
    special_vars: &[],
    builtin_types: &["Boolean", "Float", "ID", "Int", "String"],
};

const SPEC_CMAKE: CodeSpec = CodeSpec {
    line_comment: Some(b"#"),
    alt_line_comment: None,
    block_comment: None,
    nested_block_comment: false,
    single_quote_strings: false,
    char_literals: false,
    rust_mode: false,
    triple_quotes: false,
    backtick_strings: false,
    backtick_interpolation: false,
    python_strings: false,
    c_preprocessor: false,
    at_decorators: false,
    dollar_vars: true,
    allow_dollar_ident: false,
    ruby_sigils: false,
    elixir_atoms: false,
    sql_mode: false,
    case_insensitive: true,
    keywords: &[
        "break",
        "continue",
        "else",
        "elseif",
        "endforeach",
        "endfunction",
        "endif",
        "endmacro",
        "endwhile",
        "foreach",
        "function",
        "if",
        "include",
        "macro",
        "option",
        "project",
        "return",
        "set",
        "while",
    ],
    constants: &["false", "off", "on", "true"],
    special_vars: &[],
    builtin_types: &[],
};

const SPEC_DART: CodeSpec = CodeSpec {
    line_comment: Some(b"//"),
    alt_line_comment: None,
    block_comment: Some((b"/*", b"*/")),
    nested_block_comment: true,
    single_quote_strings: true,
    char_literals: false,
    rust_mode: false,
    triple_quotes: true,
    backtick_strings: false,
    backtick_interpolation: false,
    python_strings: false,
    c_preprocessor: false,
    at_decorators: true,
    dollar_vars: true,
    allow_dollar_ident: true,
    ruby_sigils: false,
    elixir_atoms: false,
    sql_mode: false,
    case_insensitive: false,
    keywords: &[
        "Function", "abstract", "as", "assert", "async", "await", "base", "break", "case", "catch",
        "class", "const", "continue", "covariant", "default", "deferred", "do", "dynamic", "else",
        "enum", "export", "extends", "extension", "external", "factory", "final", "finally", "for",
        "get", "hide", "if", "implements", "import", "in", "interface", "is", "late", "library",
        "mixin", "new", "on", "operator", "part", "required", "rethrow", "return", "sealed", "set",
        "show", "static", "switch", "sync", "throw", "try", "typedef", "var", "when", "while",
        "with", "yield",
    ],
    constants: &["false", "null", "true"],
    special_vars: &["super", "this"],
    builtin_types: &[
        "Future", "Iterable", "List", "Map", "Never", "Object", "Set", "Stream", "String",
        "Symbol", "Type", "bool", "double", "int", "num", "void",
    ],
};

const SPEC_HCL: CodeSpec = CodeSpec {
    line_comment: Some(b"#"),
    alt_line_comment: Some(b"//"),
    block_comment: Some((b"/*", b"*/")),
    nested_block_comment: false,
    single_quote_strings: false,
    char_literals: false,
    rust_mode: false,
    triple_quotes: false,
    backtick_strings: false,
    backtick_interpolation: false,
    python_strings: false,
    c_preprocessor: false,
    at_decorators: false,
    dollar_vars: true,
    allow_dollar_ident: false,
    ruby_sigils: false,
    elixir_atoms: false,
    sql_mode: false,
    case_insensitive: false,
    keywords: &[
        "check", "data", "dynamic", "else", "for", "if", "import", "in", "lifecycle", "locals",
        "module", "moved", "output", "provider", "removed", "resource", "terraform", "variable",
    ],
    constants: &["false", "null", "true"],
    special_vars: &["count", "each", "local", "path", "self", "var"],
    builtin_types: &["any", "bool", "list", "map", "number", "object", "set", "string", "tuple"],
};

const SPEC_PERL: CodeSpec = CodeSpec {
    line_comment: Some(b"#"),
    alt_line_comment: None,
    block_comment: None,
    nested_block_comment: false,
    single_quote_strings: true,
    char_literals: false,
    rust_mode: false,
    triple_quotes: false,
    backtick_strings: true,
    backtick_interpolation: false,
    python_strings: false,
    c_preprocessor: false,
    at_decorators: false,
    dollar_vars: true,
    allow_dollar_ident: false,
    ruby_sigils: true,
    elixir_atoms: false,
    sql_mode: false,
    case_insensitive: false,
    keywords: &[
        "BEGIN", "END", "and", "bless", "continue", "defined", "delete", "die", "do", "else",
        "elsif", "eq", "eval", "exists", "for", "foreach", "given", "goto", "grep", "if", "import",
        "last", "local", "map", "my", "ne", "next", "no", "not", "or", "our", "package", "pop",
        "print", "printf", "push", "qw", "redo", "require", "return", "say", "shift", "sort", "state",
        "sub", "undef", "unless", "unshift", "until", "use", "warn", "when", "while", "xor",
    ],
    constants: &["__DATA__", "__END__", "__FILE__", "__LINE__", "__PACKAGE__"],
    special_vars: &["self"],
    builtin_types: &[],
};

const SPEC_CLOJURE: CodeSpec = CodeSpec {
    line_comment: Some(b";"),
    alt_line_comment: None,
    block_comment: None,
    nested_block_comment: false,
    single_quote_strings: false,
    char_literals: false,
    rust_mode: false,
    triple_quotes: false,
    backtick_strings: false,
    backtick_interpolation: false,
    python_strings: false,
    c_preprocessor: false,
    at_decorators: false,
    dollar_vars: false,
    allow_dollar_ident: false,
    ruby_sigils: false,
    elixir_atoms: true,
    sql_mode: false,
    case_insensitive: false,
    keywords: &[
        "and", "apply", "assoc", "binding", "case", "catch", "comment", "comp", "cond", "conj",
        "def", "defmacro", "defmethod", "defmulti", "defn", "defonce", "defprotocol", "defrecord",
        "deftype", "do", "doseq", "dotimes", "doto", "finally", "fn", "for", "if", "import", "let",
        "loop", "map", "not", "ns", "or", "partial", "quote", "recur", "reduce", "require", "set",
        "throw", "try", "use", "var", "when",
    ],
    constants: &["false", "nil", "true"],
    special_vars: &[],
    builtin_types: &[],
};

const SPEC_LISP: CodeSpec = CodeSpec {
    line_comment: Some(b";"),
    alt_line_comment: None,
    block_comment: Some((b"#|", b"|#")),
    nested_block_comment: true,
    single_quote_strings: false,
    char_literals: false,
    rust_mode: false,
    triple_quotes: false,
    backtick_strings: false,
    backtick_interpolation: false,
    python_strings: false,
    c_preprocessor: false,
    at_decorators: false,
    dollar_vars: false,
    allow_dollar_ident: false,
    ruby_sigils: false,
    elixir_atoms: true,
    sql_mode: false,
    case_insensitive: false,
    keywords: &[
        "and", "begin", "case", "cond", "define", "defmacro", "defparameter", "defstruct", "defun",
        "defvar", "do", "dolist", "dotimes", "if", "lambda", "let", "loop", "not", "or", "progn",
        "provide", "quote", "require", "return", "set", "setf", "setq", "unless", "when",
    ],
    constants: &["nil", "t"],
    special_vars: &[],
    builtin_types: &[],
};

const SPEC_ERLANG: CodeSpec = CodeSpec {
    line_comment: Some(b"%"),
    alt_line_comment: None,
    block_comment: None,
    nested_block_comment: false,
    single_quote_strings: true,
    char_literals: false,
    rust_mode: false,
    triple_quotes: false,
    backtick_strings: false,
    backtick_interpolation: false,
    python_strings: false,
    c_preprocessor: false,
    at_decorators: false,
    dollar_vars: false,
    allow_dollar_ident: false,
    ruby_sigils: false,
    elixir_atoms: false,
    sql_mode: false,
    case_insensitive: false,
    keywords: &[
        "after", "and", "andalso", "band", "begin", "bnot", "bor", "bsl", "bsr", "bxor", "case",
        "catch", "cond", "div", "end", "fun", "if", "let", "maybe", "not", "of", "or", "orelse",
        "receive", "rem", "try", "when", "xor",
    ],
    constants: &["false", "ok", "true", "undefined"],
    special_vars: &[],
    builtin_types: &["atom", "binary", "boolean", "float", "integer", "list", "map", "pid", "tuple"],
};

const SPEC_OCAML: CodeSpec = CodeSpec {
    line_comment: None,
    alt_line_comment: None,
    block_comment: Some((b"(*", b"*)")),
    nested_block_comment: true,
    single_quote_strings: false,
    char_literals: true,
    rust_mode: false,
    triple_quotes: false,
    backtick_strings: false,
    backtick_interpolation: false,
    python_strings: false,
    c_preprocessor: false,
    at_decorators: false,
    dollar_vars: false,
    allow_dollar_ident: false,
    ruby_sigils: false,
    elixir_atoms: false,
    sql_mode: false,
    case_insensitive: false,
    keywords: &[
        "and", "as", "asr", "assert", "begin", "class", "constraint", "do", "done", "downto",
        "else", "end", "exception", "external", "for", "fun", "function", "functor", "if", "in",
        "include", "inherit", "initializer", "land", "lazy", "let", "lor", "lsl", "lsr", "lxor",
        "match", "method", "mod", "module", "mutable", "new", "nonrec", "object", "of", "open",
        "or", "private", "rec", "sig", "struct", "then", "to", "try", "type", "val", "virtual",
        "when", "while", "with",
    ],
    constants: &["None", "Some", "false", "true"],
    special_vars: &[],
    builtin_types: &["array", "bool", "bytes", "char", "float", "int", "list", "option", "result", "string", "unit"],
};

const SPEC_FSHARP: CodeSpec = CodeSpec {
    line_comment: Some(b"//"),
    alt_line_comment: None,
    block_comment: Some((b"(*", b"*)")),
    nested_block_comment: true,
    single_quote_strings: false,
    char_literals: true,
    rust_mode: false,
    triple_quotes: true,
    backtick_strings: false,
    backtick_interpolation: false,
    python_strings: false,
    c_preprocessor: true,
    at_decorators: false,
    dollar_vars: false,
    allow_dollar_ident: false,
    ruby_sigils: false,
    elixir_atoms: false,
    sql_mode: false,
    case_insensitive: false,
    keywords: &[
        "abstract", "and", "as", "assert", "base", "begin", "class", "default", "delegate", "do",
        "done", "downcast", "downto", "elif", "else", "end", "exception", "extern", "finally",
        "for", "fun", "function", "global", "if", "in", "inherit", "inline", "interface",
        "internal", "lazy", "let", "match", "member", "module", "mutable", "namespace", "new",
        "not", "of", "open", "or", "override", "private", "public", "rec", "return", "select",
        "static", "struct", "then", "to", "try", "type", "upcast", "use", "val", "void", "when",
        "while", "with", "yield",
    ],
    constants: &["None", "Some", "false", "null", "true"],
    special_vars: &[],
    builtin_types: &["bool", "byte", "char", "decimal", "float", "int", "list", "obj", "option", "seq", "string", "unit"],
};

const SPEC_NIX: CodeSpec = CodeSpec {
    line_comment: Some(b"#"),
    alt_line_comment: None,
    block_comment: Some((b"/*", b"*/")),
    nested_block_comment: false,
    single_quote_strings: false,
    char_literals: false,
    rust_mode: false,
    triple_quotes: false,
    backtick_strings: false,
    backtick_interpolation: false,
    python_strings: false,
    c_preprocessor: false,
    at_decorators: false,
    dollar_vars: true,
    allow_dollar_ident: false,
    ruby_sigils: false,
    elixir_atoms: false,
    sql_mode: false,
    case_insensitive: false,
    keywords: &["assert", "else", "if", "import", "in", "inherit", "let", "or", "rec", "then", "with"],
    constants: &["false", "null", "true"],
    special_vars: &["builtins", "pkgs", "self"],
    builtin_types: &[],
};

const SPEC_R: CodeSpec = CodeSpec {
    line_comment: Some(b"#"),
    alt_line_comment: None,
    block_comment: None,
    nested_block_comment: false,
    single_quote_strings: true,
    char_literals: false,
    rust_mode: false,
    triple_quotes: false,
    backtick_strings: true,
    backtick_interpolation: false,
    python_strings: false,
    c_preprocessor: false,
    at_decorators: false,
    dollar_vars: false,
    allow_dollar_ident: false,
    ruby_sigils: false,
    elixir_atoms: false,
    sql_mode: false,
    case_insensitive: false,
    keywords: &[
        "break", "else", "for", "function", "if", "in", "library", "next", "repeat", "require",
        "return", "while",
    ],
    constants: &["F", "FALSE", "Inf", "NA", "NULL", "NaN", "T", "TRUE"],
    special_vars: &[],
    builtin_types: &["character", "data.frame", "factor", "integer", "list", "logical", "matrix", "numeric", "vector"],
};

const SPEC_SOLIDITY: CodeSpec = CodeSpec {
    line_comment: Some(b"//"),
    alt_line_comment: None,
    block_comment: Some((b"/*", b"*/")),
    nested_block_comment: false,
    single_quote_strings: true,
    char_literals: false,
    rust_mode: false,
    triple_quotes: false,
    backtick_strings: false,
    backtick_interpolation: false,
    python_strings: false,
    c_preprocessor: false,
    at_decorators: false,
    dollar_vars: false,
    allow_dollar_ident: false,
    ruby_sigils: false,
    elixir_atoms: false,
    sql_mode: false,
    case_insensitive: false,
    keywords: &[
        "abstract", "as", "assembly", "break", "calldata", "catch", "constant", "constructor",
        "continue", "contract", "delete", "do", "else", "emit", "enum", "error", "event",
        "external", "fallback", "for", "function", "if", "immutable", "import", "indexed",
        "interface", "internal", "is", "library", "mapping", "memory", "modifier", "new",
        "override", "payable", "pragma", "private", "public", "pure", "receive", "require",
        "return", "returns", "revert", "storage", "struct", "try", "type", "unchecked", "using",
        "view", "virtual", "while",
    ],
    constants: &["ether", "false", "gwei", "true", "wei"],
    special_vars: &["block", "msg", "super", "this", "tx"],
    builtin_types: &[
        "address", "bool", "bytes", "bytes32", "int", "int256", "string", "uint", "uint256",
        "uint8",
    ],
};

const SPEC_GROOVY: CodeSpec = CodeSpec {
    line_comment: Some(b"//"),
    alt_line_comment: None,
    block_comment: Some((b"/*", b"*/")),
    nested_block_comment: false,
    single_quote_strings: true,
    char_literals: false,
    rust_mode: false,
    triple_quotes: true,
    backtick_strings: false,
    backtick_interpolation: false,
    python_strings: false,
    c_preprocessor: false,
    at_decorators: true,
    dollar_vars: true,
    allow_dollar_ident: false,
    ruby_sigils: false,
    elixir_atoms: false,
    sql_mode: false,
    case_insensitive: false,
    keywords: &[
        "abstract", "as", "assert", "break", "case", "catch", "class", "const", "continue", "def",
        "default", "do", "else", "enum", "extends", "final", "finally", "for", "if", "implements",
        "import", "in", "instanceof", "interface", "native", "new", "package", "private",
        "protected", "public", "return", "static", "switch", "synchronized", "throw", "throws",
        "trait", "try", "var", "while",
    ],
    constants: &["false", "null", "true"],
    special_vars: &["it", "super", "this"],
    builtin_types: &[
        "List", "Map", "Object", "Set", "String", "boolean", "byte", "char", "double", "float",
        "int", "long", "short", "void",
    ],
};

const SPEC_LATEX: CodeSpec = CodeSpec {
    line_comment: Some(b"%"),
    alt_line_comment: None,
    block_comment: None,
    nested_block_comment: false,
    single_quote_strings: false,
    char_literals: false,
    rust_mode: false,
    triple_quotes: false,
    backtick_strings: false,
    backtick_interpolation: false,
    python_strings: false,
    c_preprocessor: false,
    at_decorators: false,
    dollar_vars: false,
    allow_dollar_ident: false,
    ruby_sigils: false,
    elixir_atoms: false,
    sql_mode: false,
    case_insensitive: false,
    keywords: &[
        "begin", "chapter", "cite", "documentclass", "emph", "end", "include", "input", "item",
        "label", "newcommand", "paragraph", "ref", "renewcommand", "section", "subsection",
        "subsubsection", "textbf", "textit", "texttt", "usepackage",
    ],
    constants: &[],
    special_vars: &[],
    builtin_types: &[],
};
