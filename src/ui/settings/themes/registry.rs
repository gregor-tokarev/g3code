//! Data-only Open VSX requests. Package redirects are resolved explicitly to
//! keep every request on the registry and its official Eclipse CDN.
use super::*;
use anyhow::{Context as _, Result, bail, ensure};
use sha2::{Digest, Sha256};
use std::{
    io::Read,
    process::{Command, Stdio},
    sync::Weak,
    time::Instant,
};
use url::Url;

pub(super) const SORTS: &[(&str, &str)] = &[
    ("Most downloaded", "downloadCount"),
    ("Best rated", "rating"),
    ("Newest", "timestamp"),
    ("Most relevant", "relevance"),
];
const FILE: usize = 256 * 1024;
const PACKAGE: usize = 20 * 1024 * 1024;
const LICENSES: &[&str] = &[
    "0BSD",
    "Apache-2.0",
    "BSD-2-Clause",
    "BSD-3-Clause",
    "CC0-1.0",
    "ISC",
    "MIT",
    "MPL-2.0",
    "Unlicense",
];

#[derive(Clone)]
pub(super) struct Extension {
    pub name: String,
    pub publisher: String,
    pub description: String,
    pub downloads: u64,
    pub collection: String,
    pub source: Option<String>,
    pub icon: Option<Vec<u8>>,
    id: String,
    version: String,
    license: String,
    manifest: String,
    archive: String,
    checksum: String,
}

fn string(value: &Value) -> &str {
    value.as_str().unwrap_or("").trim()
}
fn hash(value: &str) -> String {
    format!("{:x}", Sha256::digest(value.as_bytes()))[..12].to_owned()
}
fn trusted(raw: &str, redirect: bool) -> bool {
    Url::parse(raw).is_ok_and(|url| {
        url.scheme() == "https"
            && url.username().is_empty()
            && url.password().is_none()
            && url.port().is_none()
            && (url.host_str() == Some("open-vsx.org")
                || (redirect && url.host_str() == Some("openvsx.eclipsecontent.org")))
    })
}

struct Request<'a> {
    active: &'a Weak<()>,
    started: Instant,
}
impl<'a> Request<'a> {
    fn new(active: &'a Weak<()>) -> Self {
        Self {
            active,
            started: Instant::now(),
        }
    }
    fn read(&self, url: &str, cap: usize, head: bool) -> Result<Vec<u8>> {
        let mut target = url.to_owned();
        for hop in 0..4 {
            ensure!(
                trusted(&target, hop > 0),
                "Open VSX returned an unexpected download location."
            );
            ensure!(self.active.strong_count() > 0, "Search cancelled.");
            let seconds = 10f32 - self.started.elapsed().as_secs_f32();
            ensure!(seconds > 0.01, "Open VSX took too long to respond.");
            let mut command = Command::new("curl");
            command.args([
                "-q",
                "--silent",
                "--fail",
                "--proto",
                "=https",
                "--max-time",
                &format!("{seconds:.2}"),
                "--max-filesize",
                &cap.to_string(),
                "--write-out",
                "\n%{http_code} %{redirect_url}",
            ]);
            if head {
                command.arg("--head");
            }
            let mut process = command
                .arg("--url")
                .arg(&target)
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .spawn()
                .context("Could not contact Open VSX.")?;
            let mut bytes = Vec::new();
            let result = process
                .stdout
                .take()
                .context("Could not read Open VSX.")?
                .take((cap + 8192) as u64)
                .read_to_end(&mut bytes);
            if result.is_err() || bytes.len() == cap + 8192 {
                let _ = process.kill();
            }
            let status = process.wait()?;
            result?;
            if status.code() == Some(28) {
                bail!("Open VSX took too long to respond.")
            }
            ensure!(status.success(), "Open VSX is unavailable right now.");
            let i = bytes
                .iter()
                .rposition(|&b| b == b'\n')
                .context("Open VSX returned an unreadable response.")?;
            ensure!(
                i <= cap,
                "Open VSX returned an unexpectedly large response."
            );
            let (status, next) = std::str::from_utf8(&bytes[i + 1..])?
                .split_once(' ')
                .context("Unreadable network response.")?;
            if status.starts_with('3') {
                target = next.to_owned();
                continue;
            }
            ensure!(
                status.starts_with('2'),
                "Open VSX is unavailable right now."
            );
            bytes.truncate(i);
            return Ok(bytes);
        }
        bail!("Open VSX returned an unexpected download location.")
    }
    fn manifest(&self, extension: &Extension) -> Result<()> {
        let raw = self.read(&extension.manifest, FILE, false)?;
        let manifest = object(&raw)?;
        verify_manifest(&manifest, extension)?;
        Ok(())
    }
}

pub(super) fn object(bytes: &[u8]) -> Result<Value> {
    let text = std::str::from_utf8(bytes)?.trim_start_matches('\u{feff}');
    let value: Value =
        serde_json::from_str(text).or_else(|_| serde_json::from_str(&files::jsonc(text)))?;
    ensure!(value.is_object(), "That theme file is not valid JSON.");
    Ok(value)
}

fn verify_manifest<'a>(v: &'a Value, ext: &Extension) -> Result<&'a [Value]> {
    ensure!(
        string(&v["license"]).eq_ignore_ascii_case(&ext.license),
        "That extension package does not match its advertised license."
    );
    let id = format!("{}.{}", string(&v["publisher"]), string(&v["name"]));
    ensure!(
        ext.id.eq_ignore_ascii_case(&id) && string(&v["version"]) == ext.version,
        "That extension package does not match the selected Open VSX theme."
    );
    let list = v["contributes"]["themes"]
        .as_array()
        .context("That extension does not contain color themes.")?;
    ensure!(
        (1..=40).contains(&list.len()),
        "That extension contains too many color themes to import safely."
    );
    Ok(list)
}

fn detail(namespace: &str, name: &str, active: &Weak<()>) -> Result<Option<Extension>> {
    let mut url = Url::parse("https://open-vsx.org/api")?;
    url.path_segments_mut().unwrap().extend([namespace, name]);
    let request = Request::new(active);
    let v = object(&request.read(url.as_str(), FILE, false)?)?;
    let files = &v["files"];
    let license = string(&v["license"]);
    if !LICENSES.contains(&license) {
        return Ok(None);
    }
    let id = format!("{namespace}.{name}").to_ascii_lowercase();
    let collection = if id.len() <= 119
        && id
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b".:-".contains(&c))
    {
        format!("open-vsx:{id}")
    } else {
        format!("open-vsx:{}", hash(&id))
    };
    let mut ext = Extension {
        name: v["displayName"]
            .as_str()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or(name)
            .trim()
            .chars()
            .take(160)
            .collect(),
        publisher: namespace.into(),
        source: [&v["repository"], &v["homepage"], &v["url"]]
            .iter()
            .find_map(|raw| {
                let url = Url::parse(raw.as_str().or_else(|| raw["url"].as_str())?).ok()?;
                (url.scheme() == "https" && url.username().is_empty() && url.password().is_none())
                    .then(|| url.to_string())
            }),
        icon: None,
        description: string(&v["description"]).chars().take(500).collect(),
        downloads: v["downloadCount"].as_u64().unwrap_or(0),
        version: string(&v["version"]).into(),
        license: license.into(),
        id,
        collection,
        manifest: string(&files["manifest"]).into(),
        archive: string(&files["download"]).into(),
        checksum: string(&files["sha256"]).into(),
    };
    ensure!(
        trusted(&ext.checksum, false) && !ext.version.is_empty(),
        "Open VSX returned malformed theme details."
    );
    // Fetch metadata concurrently, under one deadline for the entire result.
    let headers = std::thread::scope(|scope| -> Result<Vec<u8>> {
        let manifest =
            std::thread::Builder::new().spawn_scoped(scope, || request.manifest(&ext))?;
        let package = request.read(&ext.archive, PACKAGE, true);
        manifest
            .join()
            .map_err(|_| anyhow::anyhow!("Open VSX theme details are unavailable."))??;
        package
    })?;
    let oversized = String::from_utf8_lossy(&headers)
        .lines()
        .filter_map(|line| line.split_once(':'))
        .any(|(key, v)| {
            key.eq_ignore_ascii_case("content-length")
                && v.trim().parse::<usize>().is_ok_and(|len| len > PACKAGE)
        });
    if oversized {
        return Ok(None);
    }
    if let Some(icon) = files["icon"].as_str()
        && let Ok(bytes) = request.read(icon, FILE, false)
    {
        // Keep only small raster thumbnails. Never render an extension's SVG or HTML.
        if matches!(
            image::guess_format(&bytes),
            Ok(image::ImageFormat::Png | image::ImageFormat::Jpeg)
        ) && let Ok(reader) =
            image::ImageReader::new(std::io::Cursor::new(&bytes)).with_guessed_format()
            && let Ok((w, h)) = reader.into_dimensions()
            && w <= 512
            && h <= 512
        {
            ext.icon = Some(bytes);
        }
    }
    Ok(Some(ext))
}

pub(super) fn search(query: &str, sort: usize, active: Weak<()>) -> Result<Vec<Extension>> {
    let mut url = Url::parse("https://open-vsx.org/api/-/search")?;
    url.query_pairs_mut().extend_pairs([
        ("query", query),
        ("category", "Themes"),
        ("sortBy", SORTS[sort].1),
        ("sortOrder", "desc"),
        ("size", "16"),
    ]);
    let v = object(&Request::new(&active).read(url.as_str(), FILE * 2, false)?)?;
    let identities = v["extensions"]
        .as_array()
        .context("Open VSX returned an unreadable search response.")?
        .iter()
        .filter_map(|e| {
            let id = (string(&e["namespace"]), string(&e["name"]));
            (!id.0.is_empty() && !id.1.is_empty() && id.0.len() < 128 && id.1.len() < 128)
                .then_some(id)
        })
        .take(16)
        .collect::<Vec<_>>();
    let mut completed = 0;
    let mut found = Vec::new();
    for chunk in identities.chunks(8) {
        std::thread::scope(|scope| {
            let workers = chunk
                .iter()
                .filter_map(|&(namespace, name)| {
                    let active = &active;
                    std::thread::Builder::new()
                        .spawn_scoped(scope, move || detail(namespace, name, active))
                        .ok()
                })
                .collect::<Vec<_>>();
            for task in workers {
                if let Ok(Ok(result)) = task.join() {
                    completed += 1;
                    found.extend(result);
                }
            }
        });
        if found.len() >= 8 || active.strong_count() == 0 {
            break;
        }
    }
    ensure!(
        identities.is_empty() || completed > 0,
        "Open VSX theme details are unavailable right now."
    );
    found.truncate(8);
    Ok(found)
}

pub(super) fn install(ext: &Extension, active: Weak<()>) -> Result<Vec<Saved>> {
    Request::new(&active).manifest(ext)?;
    let bytes = Request::new(&active).read(&ext.archive, PACKAGE, false)?;
    let checksum = Request::new(&active).read(&ext.checksum, 256, false)?;
    let expected = std::str::from_utf8(&checksum)?
        .split_whitespace()
        .next()
        .unwrap_or("");
    ensure!(
        expected.len() == 64 && expected.bytes().all(|c| c.is_ascii_hexdigit()),
        "That Open VSX theme has an invalid checksum."
    );
    ensure!(
        format!("{:x}", Sha256::digest(&bytes)).eq_ignore_ascii_case(expected),
        "That Open VSX theme failed its integrity check."
    );
    let zip = super::vsix::Package::open(&bytes)?;
    let manifest = zip.json("extension/package.json")?;
    let definitions = verify_manifest(&manifest, ext)?;
    let mut saved = Vec::new();
    let mut paths = std::collections::HashMap::new();
    let mut budget = 320;
    for def in definitions {
        ensure!(active.strong_count() > 0, "Import cancelled.");
        let path = super::vsix::resolve("extension/package.json", string(&def["path"]))?;
        let mut theme = zip.theme(&path, 0, &mut budget)?;
        let name = def["label"]
            .as_str()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or(&ext.name);
        theme["displayName"] = name.trim().to_owned().into();
        if let Some(mode) = match string(&def["uiTheme"]) {
            "vs" => Some("light"),
            "vs-dark" => Some("dark"),
            "hc-black" => Some("hc-black"),
            "hc-light" => Some("hc-light"),
            _ => None,
        } {
            theme["type"] = mode.into();
        }
        let occurrence = paths.entry(path.clone()).or_insert(0);
        let source = if *occurrence == 0 {
            path
        } else {
            format!("{path}\0{occurrence}")
        };
        *occurrence += 1;
        let id = format!("ovx-theme-{}", hash(&format!("{}:{source}", ext.id)));
        let mut item = files::vscode(&theme, Some(id)).map_err(anyhow::Error::msg)?;
        item.collection = Some((ext.collection.clone(), ext.name.chars().take(48).collect()));
        saved.push(item);
    }
    let mode = regex::Regex::new(r"(?i)\b(?:light|dark)\b")?;
    let mut pairs = std::collections::HashMap::<String, Vec<usize>>::new();
    for (index, t) in saved.iter().enumerate() {
        let label = mode
            .replace_all(&t.name, " ")
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        if label != t.name && label.bytes().any(|c| c.is_ascii_alphanumeric()) {
            pairs.entry(label).or_default().push(index);
        }
    }
    for (label, indices) in pairs {
        if let [i, j] = indices[..]
            && saved[i].single() != saved[j].single()
        {
            let mut ids = [saved[i].id.as_str(), saved[j].id.as_str()];
            ids.sort();
            let id = format!(
                "ovx-theme-{}",
                hash(&format!("{}:{}", ext.id, ids.join(":")))
            );
            let other = usize::from(saved[i].single() == Some(true));
            saved[i].palettes[other] = saved[j].palettes[other].take();
            saved[i].name = label;
            saved[i].id = id;
        }
    }
    saved.retain(|t| t.palettes.iter().any(Option::is_some));
    let mut names = std::collections::HashSet::new();
    for theme in &mut saved {
        let base = theme.name.clone();
        let mut n = 2;
        while !names.insert(theme.name.to_lowercase()) {
            theme.name = format!("{} {n}", base.chars().take(45).collect::<String>());
            n += 1;
        }
    }
    Ok(saved)
}
