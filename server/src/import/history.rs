//! On-demand accounting for local session logs. Clients can request counts,
//! never choose which paths the server opens. Ordinary settings updates and
//! transcript discovery have no authority to grant this access.
use super::usage::{SessionUsage, native_key, session_key, update_model};
use crate::{Engine, Event, Id, Provider, UsageHistory, now, provider::Runtime, store::Store};
use anyhow::{Context, Result, ensure};
use std::{
    collections::{BTreeMap, HashSet},
    fs::{self, OpenOptions},
    io::{BufRead, BufReader, Read},
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::{Duration, Instant, UNIX_EPOCH},
};

pub(crate) const KEEP_SECONDS: i64 = 92 * 86400;
const FILE_BUDGET: u64 = 512 << 20;
const MAX_SAMPLES: usize = 20_000;
const MAX_ENTRIES: usize = 50_000;
const MAX_FILES: usize = 8_192;
const LINE_LIMIT: u64 = 16 << 20;

type EngineRef = Arc<Mutex<Engine>>;

fn pi_sessions(agent: &Path, home: &Path) -> Result<PathBuf> {
    // Read only the directory setting, with a bounded read and no symlinks
    // or named pipes. A relative sessionDir is specific to a launch cwd.
    #[derive(serde::Deserialize)]
    struct PiSettings {
        #[serde(rename = "sessionDir")]
        directory: Option<PathBuf>,
    }
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(nix::libc::O_NOFOLLOW | nix::libc::O_NONBLOCK);
    }
    let file = match options.open(agent.join("settings.json")) {
        Ok(file) => file,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(agent.join("sessions")),
        Err(_) => anyhow::bail!("Cannot read the Pi session location."),
    };
    ensure!(
        file.metadata()?.is_file(),
        "Pi settings must be a regular file."
    );
    let settings: PiSettings = serde_json::from_reader(BufReader::new(file.take(256 << 10)))
        .context("Cannot determine the Pi session location.")?;
    if let Some(path) = settings.directory {
        if path.is_absolute() {
            return Ok(path);
        }
        if let Ok(relative) = path.strip_prefix("~") {
            return Ok(home.join(relative));
        }
    }
    Ok(agent.join("sessions"))
}

pub(crate) fn location(db: &Store, providers: &[Provider], name: &str) -> Result<(PathBuf, Id)> {
    let provider = providers
        .iter()
        .find(|p| !p.custom && p.name == name && p.driver_name() == name)
        .context("Unknown built-in provider.")?;
    let path = session_directory(&Runtime::load(db, provider)?, name)?;
    let key = session_key(name, path.as_os_str().as_encoded_bytes());
    Ok((path, key))
}

// Import can use each enabled provider instance. Only the built-in provider
// above can opt into ongoing accounting, tied to the exact directory.
pub(super) fn session_directory(runtime: &Runtime, name: &str) -> Result<PathBuf> {
    let variable = |var: &str| {
        runtime
            .env
            .get(var)
            .map(std::ffi::OsString::from)
            .or_else(|| std::env::var_os(var))
    };
    let home = runtime
        .env
        .get("HOME")
        .map(PathBuf::from)
        .or_else(dirs::home_dir)
        .filter(|p| p.is_absolute())
        .context("Cannot locate the provider home folder.")?;
    let directory = |var: &str, default: &str| -> Result<PathBuf> {
        let Some(value) = variable(var) else {
            return Ok(home.join(default));
        };
        let dir = PathBuf::from(value);
        if dir.is_absolute() {
            Ok(dir)
        } else if let Ok(suffix) = dir.strip_prefix("~") {
            Ok(home.join(suffix))
        } else {
            anyhow::bail!("Use an absolute folder for {var} before enabling history.")
        }
    };
    let path = match name {
        "Codex" => directory("CODEX_HOME", ".codex")?.join("sessions"),
        "Claude" => directory("CLAUDE_CONFIG_DIR", ".claude")?.join("projects"),
        "Pi" if variable("PI_CODING_AGENT_SESSION_DIR").is_some() => {
            directory("PI_CODING_AGENT_SESSION_DIR", ".pi/agent/sessions")?
        }
        "Pi" => pi_sessions(&directory("PI_CODING_AGENT_DIR", ".pi/agent")?, &home)?,
        _ => anyhow::bail!("This provider has no local session reader."),
    };
    let path = match path.canonicalize() {
        Ok(p) => p,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => path,
        Err(_) => anyhow::bail!("Cannot access the {name} session folder."),
    };
    ensure!(
        path.is_absolute() && path.parent().is_some() && path != home,
        "Choose a dedicated session folder for {name}."
    );
    Ok(path)
}

pub(crate) fn configure(engine: &mut Engine, provider: &str, allowed: bool) -> Result<()> {
    let sources = engine
        .state
        .usage_history
        .as_mut()
        .context("Session accounting is unavailable.")?;
    if sources.contains_key(provider) == allowed {
        return Ok(());
    }
    if allowed {
        let (_, directory) = location(&engine.db, &engine.state.providers, provider)?;
        ensure!(
            engine
                .state
                .options
                .preferences
                .get(&format!("usage.show.{provider}"))
                .is_some_and(|s| s == "true"),
            "Enable Usage access first."
        );
        let rev = Id::new_v4();
        engine
            .db
            .set_usage_permission(provider, Some((directory, rev)))?;
        sources.insert(provider.to_string(), rev);
    } else {
        engine.db.set_usage_permission(provider, None)?;
        sources.remove(provider);
    }
    engine.emit(Event::Snapshot(engine.state.clone()));
    Ok(())
}

fn valid(engine: &Engine, provider: &str, revision: Id) -> Result<()> {
    ensure!(
        engine.state.active_history_sources().get(provider) == Some(&revision),
        "Session history access changed. Refresh usage."
    );
    Ok(())
}

fn stamp(m: &fs::Metadata) -> Option<(i64, u64)> {
    let nanos = m
        .modified()
        .ok()?
        .duration_since(UNIX_EPOCH)
        .ok()?
        .as_nanos();
    Some((nanos.try_into().ok()?, m.len()))
}

#[derive(Default)]
struct Parsed {
    samples: Vec<crate::UsageSample>,
    incomplete: bool,
}

fn counters(
    file: &Path,
    expected: (i64, u64),
    provider: &str,
    started: Instant,
    budget: &mut u64,
) -> Result<Parsed> {
    let input = super::transcript::open(file)?;
    let meta = input.metadata()?;
    ensure!(stamp(&meta) == Some(expected), "Session changed.");
    super::transcript::consume(file, input, meta.len(), budget, |reader| {
        read_counters(reader, file, provider, started)
    })
}

fn read_counters(
    reader: &mut super::transcript::Reader,
    file: &Path,
    provider: &str,
    started: Instant,
) -> Result<Parsed> {
    let mut row = Vec::new();
    let mut usage = SessionUsage::default();
    let mut model = String::new();
    let mut incomplete = false;
    let mut count = 0;
    loop {
        row.clear();
        if reader
            .by_ref()
            .take(LINE_LIMIT + 1)
            .read_until(b'\n', &mut row)?
            == 0
        {
            break;
        }
        count += 1;
        ensure!(
            count <= 100_000 && started.elapsed() < Duration::from_secs(16),
            "Scan limit reached."
        );
        if row.len() as u64 > LINE_LIMIT {
            if row.last() != Some(&b'\n') {
                reader.skip_until(b'\n')?;
            }
            incomplete = true;
            continue;
        }
        if row.iter().all(u8::is_ascii_whitespace) {
            continue;
        }
        // Do not deserialize conversation text, tool logs or image records
        // that cannot contribute a model, session identity or token count.
        let Ok(line) = std::str::from_utf8(&row) else {
            incomplete = true;
            continue;
        };
        let relevant = match provider {
            "Codex" => [
                "\"session_meta\"",
                "\"turn_context\"",
                "\"token_usage_record\"",
                "\"token_count\"",
                "\"thread_settings_applied\"",
            ]
            .iter()
            .any(|s| line.contains(s)),
            "Claude" => line.contains("\"usage\""),
            "Pi" => line.contains("\"usage\"") || line.contains("\"session\""),
            _ => false,
        };
        if !relevant {
            continue;
        }
        let Ok(value) = serde_json::from_str::<serde_json::Value>(line) else {
            incomplete = true;
            continue;
        };
        update_model(&value, &mut model);
        usage.record(&value, &model);
    }
    let mut samples = usage.finish(provider, file);
    let current = now();
    samples.retain(|s| s.timestamp >= current - KEEP_SECONDS && s.timestamp <= current + 86400);
    Ok(Parsed {
        samples,
        incomplete,
    })
}

fn refresh(
    engine: &EngineRef,
    provider: &str,
    revision: Id,
    started: Instant,
    report: &mut UsageHistory,
) -> Result<()> {
    let (root, index) = {
        let e = engine.lock().unwrap();
        valid(&e, provider, revision)?;
        let (root, location_key) = location(&e.db, &e.state.providers, provider)?;
        ensure!(
            e.db.usage_location(provider)? == location_key,
            "{provider} session folder changed. Turn local history off and on again."
        );
        (root, e.db.usage_index(provider)?)
    };
    if !root.try_exists()? {
        return Ok(());
    }
    ensure!(
        root.is_dir(),
        "The {provider} session location must be a folder."
    );
    let mut files = Vec::new();
    let mut skipped = 0usize;
    let mut limited = false;
    let mut remaining = FILE_BUDGET;
    let walker = ignore::WalkBuilder::new(&root)
        .standard_filters(false)
        .max_depth(Some(5))
        .follow_links(false)
        .filter_entry(|e| e.file_name() != "subagents")
        .build();
    let since = now() - KEEP_SECONDS;
    for (index, entry) in walker.enumerate() {
        if index >= MAX_ENTRIES || started.elapsed() >= Duration::from_secs(16) {
            limited = true;
            break;
        }
        let Ok(entry) = entry else {
            skipped += 1;
            continue;
        };
        if !entry.file_type().is_some_and(|t| t.is_file())
            || !super::transcript::supported(entry.path(), provider)
        {
            continue;
        }
        let Some(stamp) = entry.metadata().ok().and_then(|m| stamp(&m)) else {
            skipped += 1;
            continue;
        };
        if stamp.0 / 1_000_000_000 >= since {
            files.push((stamp, entry.into_path()));
        }
    }
    files.sort_unstable_by(|a, b| b.cmp(a));
    limited |= files.len() > MAX_FILES;
    for (stamp, path) in files.into_iter().take(MAX_FILES) {
        let file = session_key(provider, path.as_os_str().as_encoded_bytes());
        if index.get(&file) == Some(&stamp) {
            continue;
        }
        if started.elapsed() >= Duration::from_secs(16) {
            limited = true;
            break;
        }
        if stamp.1 > FILE_BUDGET {
            skipped += 1;
            continue;
        }
        if stamp.1 > remaining {
            limited = true;
            continue;
        }
        valid(&engine.lock().unwrap(), provider, revision)?;
        // Recheck containment if a parent directory changed during enumeration.
        if !path
            .canonicalize()
            .is_ok_and(|p| p == path && p.starts_with(&root))
        {
            skipped += 1;
            continue;
        }
        let Ok(parsed) = counters(&path, stamp, provider, started, &mut remaining) else {
            skipped += 1;
            continue;
        };
        let latest = parsed
            .samples
            .iter()
            .map(|s| s.timestamp)
            .max()
            .unwrap_or(stamp.0 / 1_000_000_000)
            .min(now());
        let encoded = serde_json::to_string(&parsed.samples)?;
        let e = engine.lock().unwrap();
        valid(&e, provider, revision)?;
        e.db.save_usage_file(provider, file, stamp, latest, &encoded, parsed.incomplete)?;
    }
    let (incomplete, trimmed) = engine.lock().unwrap().db.trim_usage(provider)?;
    skipped += incomplete;
    if trimmed {
        report.notices.push(format!(
            "{provider} · Only the most recent session counts fit in the local cache."
        ));
    }
    if skipped > 0 {
        let files = if skipped == 1 { "file" } else { "files" };
        report.notices.push(format!(
            "{provider} · Couldn’t fully read {skipped} history {files}. Counts may be partial."
        ));
    }
    if limited {
        report.notices.push(format!(
            "{provider} · History scan limit reached. Refresh to continue with remaining sessions."
        ));
    }
    Ok(())
}

pub(crate) fn read(engine: &EngineRef) -> Result<UsageHistory> {
    let started = Instant::now();
    let sources = {
        let mut e = engine.lock().unwrap();
        if e.state.active_history_sources().is_empty() {
            return Ok(UsageHistory::default());
        }
        let verified = e.db.usage_permissions(&e.state.providers)?;
        if e.state.usage_history.as_ref() != Some(&verified) {
            e.state.usage_history = Some(verified);
            e.emit(Event::Snapshot(e.state.clone()));
        }
        e.state.active_history_sources()
    };
    let mut report = UsageHistory::default();
    for (provider, revision) in &sources {
        refresh(engine, provider, *revision, started, &mut report)?;
    }
    collect(engine, sources, &mut report)?;
    Ok(report)
}

fn collect(
    engine: &EngineRef,
    sources: BTreeMap<String, Id>,
    report: &mut UsageHistory,
) -> Result<()> {
    let mut counted = HashSet::new();
    {
        let e = engine.lock().unwrap();
        for t in &e.state.threads {
            for sample in &t.usage_samples {
                counted.extend(sample.imported_session.or(sample.native_session));
            }
            for (name, session) in &t.sessions {
                let driver = e
                    .state
                    .providers
                    .iter()
                    .find(|p| p.name == *name)
                    .map_or(name.as_str(), |p| p.driver_name());
                counted.insert(native_key(driver, session));
            }
        }
    }
    let since = now() - KEEP_SECONDS;
    let mut remaining = 12 << 20;
    'sources: for (name, rev) in &sources {
        let mut cursor = None;
        loop {
            let page = {
                let e = engine.lock().unwrap();
                valid(&e, name, *rev)?;
                e.db.usage_rows(name, cursor.take())?
            };
            if page.is_empty() {
                break;
            }
            for (latest, file, data) in page {
                cursor = Some((latest, file));
                let samples: Vec<crate::UsageSample> = serde_json::from_str(&data)?;
                let Some(key) = samples.first().and_then(|s| s.imported_session) else {
                    continue;
                };
                if !counted.insert(key) {
                    continue;
                }
                if report.samples.len() + samples.len() > MAX_SAMPLES || data.len() > remaining {
                    report.notices.push(
                        "History is very large. Only a subset of sessions is shown.".to_owned(),
                    );
                    break 'sources;
                }
                remaining -= data.len();
                report
                    .samples
                    .extend(samples.into_iter().filter(|s| s.timestamp >= since));
            }
        }
    }
    ensure!(
        engine.lock().unwrap().state.active_history_sources() == sources,
        "History access changed. Refresh usage."
    );
    Ok(())
}
