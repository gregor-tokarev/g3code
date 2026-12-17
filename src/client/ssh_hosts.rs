//! Suggestions for the local SSH picker. Never run SSH, Match exec or a
//! connection command while browsing. The selected alias still goes to OpenSSH.
use super::Endpoint;
use glob::{MatchOptions, Pattern, glob_with};
use std::{
    collections::{BTreeSet, HashSet},
    fs, io,
    path::{Path, PathBuf},
};

#[derive(Clone)]
pub(crate) struct Suggestion {
    pub alias: String,
    pub hostname: String,
    pub port: Option<u16>,
}

impl Suggestion {
    pub fn address(&self) -> String {
        match self.port {
            None => self.hostname.clone(),
            Some(p) if self.hostname.contains(':') => format!("[{}]:{p}", self.hostname),
            Some(p) => format!("{}:{p}", self.hostname),
        }
    }
}

type Condition = Option<Vec<(bool, Pattern)>>;
struct Rule {
    conditions: Vec<Condition>,
    field: String,
    value: Option<String>,
}

#[derive(Default)]
struct Config {
    aliases: BTreeSet<String>,
    visited: HashSet<PathBuf>,
    rules: Vec<Rule>,
    bytes: u64,
}

fn literal(name: &str) -> bool {
    matches!(Endpoint::ssh(name, "", ""), Ok(Endpoint::Ssh { host, username, port: None }) if host == name && username.is_empty())
}

fn matches(patterns: &[(bool, Pattern)], host: &str) -> bool {
    let mut found = false;
    for (exclude, pattern) in patterns {
        if pattern.matches(host) {
            if *exclude {
                return false;
            }
            found = true;
        }
    }
    found
}

impl Config {
    fn read(&mut self, path: &Path) -> io::Result<String> {
        let meta = match fs::metadata(path) {
            Ok(meta) => meta,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(String::new()),
            Err(e) => return Err(e),
        };
        if !meta.is_file() {
            return Ok(String::new());
        }
        self.bytes = self.bytes.saturating_add(meta.len());
        if self.bytes > 32 * 1024 * 1024 {
            return Err(io::Error::other("SSH configuration too large"));
        }
        fs::read_to_string(path)
    }

    fn parse(&mut self, home: &Path, path: &Path, inherited: &[Condition]) -> io::Result<()> {
        if inherited.len() > 32 || self.visited.len() > 1024 {
            return Err(io::Error::other("Too many SSH includes"));
        }
        if !self
            .visited
            .insert(fs::canonicalize(path).unwrap_or_else(|_| path.to_owned()))
        {
            self.rules.push(Rule {
                conditions: inherited.to_vec(),
                field: String::new(),
                value: None,
            });
            return Ok(());
        }
        let mut conditions = inherited.to_vec();
        conditions.push(Some(vec![(false, Pattern::new("*").unwrap())]));
        for line in self.read(path)?.lines() {
            let Some((key, rest)) = line.trim().split_once([' ', '\t', '=']) else {
                continue;
            };
            let rest = rest.trim_start();
            let args = shlex::split(rest.strip_prefix('=').unwrap_or(rest));
            let field = key.to_ascii_lowercase();
            match field.as_str() {
                "host" | "match" => {
                    let mut condition = None;
                    if field == "host"
                        && let Some(args) = args
                    {
                        let mut patterns = Vec::new();
                        for name in args {
                            let exclude = name.starts_with('!');
                            if literal(&name) {
                                self.aliases.insert(name.clone());
                            }
                            if let Ok(p) = Pattern::new(name.strip_prefix('!').unwrap_or(&name)) {
                                patterns.push((exclude, p));
                            }
                        }
                        condition = Some(patterns);
                    }
                    conditions[inherited.len()] = condition;
                }
                "hostname" | "port" => self.rules.push(Rule {
                    conditions: conditions.clone(),
                    field,
                    value: args.and_then(|mut v| (v.len() == 1).then(|| v.remove(0))),
                }),
                "include" => {
                    for include in args.unwrap_or_default() {
                        if include.contains(['%', '$', '['])
                            || (include.starts_with('~') && !include.starts_with("~/"))
                        {
                            self.rules.push(Rule {
                                conditions: conditions.clone(),
                                field: String::new(),
                                value: None,
                            });
                            continue;
                        }
                        let path = if let Some(rest) = include.strip_prefix("~/") {
                            home.join(rest)
                        } else {
                            home.join(".ssh").join(include)
                        };
                        let opts = MatchOptions {
                            require_literal_separator: true,
                            require_literal_leading_dot: true,
                            ..MatchOptions::new()
                        };
                        if let Ok(files) = glob_with(&path.to_string_lossy(), opts) {
                            for file in files.flatten() {
                                self.parse(home, &file, &conditions)?;
                            }
                        }
                    }
                }
                _ => {}
            }
        }
        Ok(())
    }

    // First match wins. An uncertain rule, such as a Match clause, prevents
    // guessing an address from a lower-priority default.
    fn lookup<'a>(&'a self, alias: &str, field: &str, default: Option<&'a str>) -> Option<&'a str> {
        for rule in &self.rules {
            if (!rule.field.is_empty() && rule.field != field)
                || rule.conditions.iter().flatten().any(|p| !matches(p, alias))
            {
                continue;
            }
            if rule.conditions.iter().any(Option::is_none) {
                return None;
            }
            return rule.value.as_deref();
        }
        default
    }
}

fn parse_known(name: &str) -> Option<(&str, Option<u16>)> {
    if let Some(host) = name.strip_prefix('[') {
        let (host, port) = host.split_once("]:")?;
        return Some((host, Some(port.parse::<u16>().ok().filter(|p| *p > 0)?)));
    }
    let host = match name.split_once(':') {
        Some((host, suffix)) if !suffix.contains(':') => host,
        _ => name,
    };
    Some((host, None))
}

pub(crate) fn discover() -> io::Result<Vec<Suggestion>> {
    let Some(home) = std::env::var_os("HOME")
        .filter(|h| !h.is_empty())
        .map(PathBuf::from)
    else {
        return Ok(Vec::new());
    };
    let mut config = Config::default();
    config.parse(&home, &home.join(".ssh/config"), &[])?;
    let mut suggestions = Vec::new();
    let mut names = HashSet::new();
    let mut destinations = HashSet::new();
    for alias in &config.aliases {
        let hostname = config
            .lookup(alias, "hostname", None)
            .map(|s| s.replace("%h", alias))
            .filter(|s| literal(s))
            .unwrap_or_else(|| alias.clone());
        let port = config
            .lookup(alias, "port", Some("22"))
            .and_then(|s| s.parse::<u16>().ok())
            .filter(|p| *p != 0);
        for name in [alias, &hostname] {
            names.insert(name.to_lowercase());
            destinations.insert((name.to_lowercase(), port));
        }
        suggestions.push(Suggestion {
            alias: alias.clone(),
            hostname,
            port: None,
        });
    }
    let mut known = HashSet::new();
    for line in config.read(&home.join(".ssh/known_hosts"))?.lines() {
        let mut parts = line.split_whitespace();
        let field = match parts.next() {
            Some("@cert-authority") => parts.next().unwrap_or_default(),
            Some(first) if !first.starts_with(['#', '@', '|']) => first,
            _ => continue,
        };
        for name in field.split(',') {
            let Some((host, port)) = parse_known(name) else {
                continue;
            };
            if !literal(host) {
                continue;
            }
            let key = host.to_lowercase();
            if (port.is_none() && names.contains(&key))
                || destinations.contains(&(key.clone(), port))
                || destinations.contains(&(key, None))
                || !known.insert((host.to_owned(), port))
            {
                continue;
            }
            suggestions.push(Suggestion {
                alias: host.into(),
                hostname: host.into(),
                port,
            });
        }
    }
    suggestions.sort_by_cached_key(|s| (s.alias.to_lowercase(), s.port));
    Ok(suggestions)
}
