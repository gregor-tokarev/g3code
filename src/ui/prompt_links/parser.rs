use super::*;
use url::Url;

const LIMIT: usize = 8000;
pub(in crate::ui) const MAX_URL_BYTES: usize = 128 * 1024;

#[derive(Default)]
pub(in crate::ui) struct Link {
    pub environment: Option<Id>,
    pub thread: Option<Id>,
    pub repository: Option<String>,
    pub pull: Option<String>,
    pub text: String,
    pub details: Details,
}

/// Only accept links for our desktop scheme or the exact hosted origin.
/// Other links on that site (including auth and pairing) keep their own handler.
fn target(raw: &str) -> Option<Url> {
    if !(raw.starts_with("https://app.t3.codes/")
        || raw.starts_with("g3code://")
        || raw.starts_with("t3code://"))
    {
        return None;
    }
    let url = Url::parse(raw).ok()?;
    if url.port().is_some() || !url.username().is_empty() || url.password().is_some() {
        return None;
    }
    let path = url.path().trim_end_matches('/');
    let supported = match (url.scheme(), url.host_str()?) {
        ("https", "app.t3.codes") => {
            path == "/new"
                || path.starts_with("/threads/")
                || path.split('/').count() == 3 && url.query_pairs().any(|(k, _)| k == "prompt")
        }
        ("g3code" | "t3code", "new") => path.is_empty(),
        ("g3code" | "t3code", "threads") => !path.is_empty(),
        _ => false,
    };
    supported.then_some(url)
}

pub(in crate::ui) fn recognizes(raw: &str) -> bool {
    target(raw).is_some()
}

fn hidden(c: char) -> bool {
    matches!(c as u32,
        0..=8 | 11 |12| 14..=31 | 127..=159 | 0xad | 0x34f | 0x61c |
        0x115f..=0x1160 | 0x17b4..=0x17b5 | 0x180b..=0x180f |
        0x200b | 0x200c | 0x200e | 0x200f | 0x202a..=0x202e |
        0x2060..=0x206f | 0x3164 | 0xfe00..=0xfe0d | 0xfeff | 0xffa0 |
        0xfff0..=0xfffb | 0x1bca0..=0x1bca3 | 0x1d173..=0x1d17a |
        0xe0000..=0xe0fff)
}

fn emoji(c: char) -> bool {
    matches!(c as u32, 0x1f000..=0x1faff | 0x2190..=0x2bff | 0xfe0f)
}

fn sanitize(text: &str) -> (String, usize) {
    let mut removed = 0;
    let mut visible = text
        .replace("\r\n", "\n")
        .replace(['\r', '\u{2028}', '\u{2029}'], "\n");
    visible.retain(|c| {
        removed += usize::from(hidden(c));
        !hidden(c)
    });
    let mut chars = visible.chars().peekable();
    let mut previous = None;
    let mut clean = String::with_capacity(visible.len());
    while let Some(c) = chars.next() {
        if c != '\u{200d}'
            || previous.is_some_and(emoji) && chars.peek().copied().is_some_and(emoji)
        {
            clean.push(c);
        } else {
            removed += 1;
        }
        previous = Some(c);
    }
    (trim(&clean).to_owned(), removed)
}

fn trim(text: &str) -> &str {
    let text = text.trim_end();
    let body = text.trim_start();
    let command = body
        .split_whitespace()
        .next()
        .and_then(|s| s.strip_prefix('/'))
        .is_some_and(|s| !s.is_empty() && !s.contains('/'));
    if text.contains('\n') && !command {
        let blank = &text[..text.len() - body.len()];
        &text[blank.rfind('\n').map_or(0, |i| i + 1)..]
    } else {
        body
    }
}

pub(in crate::ui) fn shareable(text: &str) -> Option<&str> {
    let prompt = trim(text);
    if prompt.is_empty() || prompt.encode_utf16().take(LIMIT + 1).count() > LIMIT {
        return None;
    }
    (!sanitize(prompt).0.is_empty()).then_some(prompt)
}

/// The canonical form is also what ProjectRepository::prompt_link_target
/// returns. A clone dialog must never receive credentials or arbitrary hosts.
fn repository(value: &str) -> Option<String> {
    let value = value.trim();
    let (host, path) = if let Some(rest) = value.strip_prefix("https://") {
        rest.split_once('/')?
    } else {
        ("github.com", value)
    };
    let path = path.trim_end_matches('/');
    let path = if path.to_ascii_lowercase().ends_with(".git") {
        &path[..path.len() - 4]
    } else {
        path
    };
    let parts = path.split('/').collect::<Vec<_>>();
    if parts.len() < 2
        || path.len() > 512
        || parts.iter().any(|s| {
            s.trim_matches('.').is_empty()
                || s.starts_with('-')
                || !s
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || b"._-".contains(&c))
        })
    {
        return None;
    }
    match host.to_ascii_lowercase().as_str() {
        "github.com"
            if parts.len() == 2
                && parts[0].len() <= 39
                && parts[1].len() <= 100
                && !parts[0].contains('.')
                && !parts[0].starts_with('_')
                && !parts[0].ends_with('_') =>
        {
            Some(path.to_owned())
        }
        "gitlab.com" => Some(format!("https://gitlab.com/{path}")),
        "bitbucket.org" if parts.len() == 2 => Some(format!("https://bitbucket.org/{path}")),
        _ => None,
    }
}

pub(super) fn clone_url(repo: &str) -> String {
    if repo.starts_with("https://") {
        repo.to_owned()
    } else {
        format!("https://github.com/{repo}")
    }
}

fn pull_request(value: &str) -> Option<(String, String)> {
    let value = value.trim();
    let (path, id, sep) = if value.starts_with("https://") {
        let sep = if value.starts_with("https://gitlab.com/") {
            "/-/merge_requests/"
        } else if value.starts_with("https://bitbucket.org/") {
            "/pull-requests/"
        } else if value.starts_with("https://github.com/") {
            "/pull/"
        } else {
            return None;
        };
        let (path, id) = value.split_once(sep)?;
        (path, id.split(['?', '#', '/']).next()?, sep)
    } else {
        let (path, id) = value.rsplit_once(['#', '/'])?;
        (path, id, "/pull/")
    };
    let repo = repository(path)?;
    if !id.bytes().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let number = id.parse::<u64>().ok().filter(|n| *n > 0)?;
    let url = format!("{}{sep}{number}", clone_url(&repo));
    Some((repo, url))
}

pub(super) fn parse(raw: &str) -> Result<Link, &'static str> {
    let too_long = "This prompt is longer than 8,000 characters. G3 Code did not open it.";
    if raw.len() > MAX_URL_BYTES {
        return Err(too_long);
    }
    let url = target(raw).ok_or("This is not a supported prompt link.")?;
    let param = |name: &str| {
        url.query_pairs()
            .find(|(k, _)| k == name)
            .map(|(_, v)| v.into_owned())
    };
    let mut link = Link::default();
    if let Some(raw) = param("prompt") {
        if raw.encode_utf16().count() > LIMIT {
            return Err(too_long);
        }
        let (text, removed) = sanitize(&raw);
        if text.is_empty() && removed > 0 {
            return Err("This prompt contains only hidden characters. G3 Code did not open it.");
        }
        // A link carries plain text. It cannot authorize access to a local
        // conversation or bring along hidden review, terminal or reply data.
        if api::ReplyTo::split(&text).is_some()
            || !api::message_links(&text).is_empty()
            || composer::thread::unbound(&text) != text
        {
            return Err("This link contains private context. Share a plain text prompt instead.");
        }
        link.text = text;
        link.details.removed = removed;
    }
    if url.host_str() == Some("new")
        || url.scheme() == "https" && url.path().trim_end_matches('/') == "/new"
    {
        if let Some(pr) = param("pr") {
            let (repo, pull) =
                pull_request(&pr).ok_or("This link names a pull request G3 Code cannot read.")?;
            link.repository = Some(repo);
            link.pull = Some(pull);
            return Ok(link);
        }
        if link.text.is_empty() {
            return Err("This link has no prompt.");
        }
        if let Some(repo) = param("repo") {
            link.repository =
                Some(repository(&repo).ok_or("This link names a repository G3 Code cannot read.")?);
        }
        let field = |key| {
            param(key)
                .map(|s| s.trim().to_owned())
                .filter(|s| !s.is_empty())
        };
        link.details.provider = field("provider");
        link.details.model = field("model");
        return Ok(link);
    }
    let unavailable = "This thread is not available on a connected G3 Code machine.";
    let path = url.path().trim_end_matches('/');
    let path = if url.scheme() == "https" {
        path.strip_prefix("/threads").unwrap_or(path)
    } else {
        path
    };
    let path = path.strip_prefix('/').ok_or(unavailable)?;
    let id = |value: &str| Id::parse_str(value).map_err(|_| unavailable);
    let thread = if let Some((machine, thread)) = path.split_once('/') {
        link.environment = Some(id(machine)?);
        thread
    } else if url.scheme() == "g3code" {
        path
    } else {
        return Err(unavailable);
    };
    link.thread = Some(id(thread)?);
    Ok(link)
}
