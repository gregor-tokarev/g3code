//! Release discovery and staging run on Tokio. Only the desktop can start
//! an installer, even on a remote workspace.
use anyhow::{Context, Result, ensure};
use g3_server::http_client::{Client, Response, StatusCode, redirect};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::{
    env, fs,
    os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::{Duration, Instant},
};
use tokio::io::AsyncWriteExt;
use url::Url;

const RELEASES: &str = "https://github.com/gregor-tokarev/g3code/releases";
const API: &str = "https://api.github.com/repos/gregor-tokarev/g3code/releases";
const VERSION: &str = env!("CARGO_PKG_VERSION");
const LOCK_FILE: &str = ".g3code-update.lock";
const STAGING_PREFIX: &str = ".g3code-update-";

#[derive(Clone, Deserialize)]
pub struct Manifest {
    pub version: String,
    pub url: String,
    sha256: String,
}

pub enum State {
    Idle,
    Checking,
    UpToDate,
    Available(Manifest),
    DownloadFailed {
        manifest: Manifest,
        message: String,
    },
    Downloading {
        version: String,
        downloaded: u64,
        total: Option<u64>,
    },
    Verifying(String),
    Ready(String),
    InstallFailed {
        version: String,
        message: String,
    },
    Error(String),
}

impl State {
    pub fn status(&self) -> String {
        match self {
            Self::Idle => "Check for a new version of G3 Code and its embedded server.".into(),
            Self::Checking => "Checking for updates…".into(),
            Self::UpToDate => "G3 Code is up to date.".into(),
            Self::Available(m) => format!("G3 Code {} is available.", m.version),
            Self::DownloadFailed { message, .. } => format!("Download failed. {message}"),
            Self::Downloading {
                version,
                downloaded,
                total,
            } => match total.filter(|n| *n > 0) {
                Some(n) => format!("Downloading {version}… {}%", downloaded * 100 / n),
                None => format!("Downloading {version}… {:.1} MB", *downloaded as f64 / 1e6),
            },
            Self::Verifying(v) => format!("Verifying G3 Code {v}…"),
            Self::Ready(v) => format!("G3 Code {v} is ready to install."),
            Self::InstallFailed { message, .. } => format!("Install failed. {message}"),
            Self::Error(message) => format!("Update failed. {message}"),
        }
    }

    pub fn download_percent(&self) -> Option<f32> {
        match self {
            Self::Downloading {
                downloaded,
                total: Some(total),
                ..
            } if *total > 0 => Some(((*downloaded as f64 / *total as f64) * 100.0).clamp(0.0, 100.0) as f32),
            Self::Verifying(_) => Some(100.0),
            _ => None,
        }
    }

    pub fn is_downloading(&self) -> bool {
        matches!(self, Self::Downloading { .. } | Self::Verifying(_))
    }

    pub fn version(&self) -> Option<&str> {
        match self {
            Self::Available(m) | Self::DownloadFailed { manifest: m, .. } => Some(&m.version),
            Self::Downloading { version, .. }
            | Self::Verifying(version)
            | Self::Ready(version)
            | Self::InstallFailed { version, .. } => Some(version),
            Self::Idle | Self::Checking | Self::UpToDate | Self::Error(_) => None,
        }
    }
}

#[derive(Clone, Copy)]
struct Package {
    target: &'static str,
    suffix: &'static str,
}

#[cfg(target_os = "macos")]
fn package() -> Package {
    Package {
        target: "macos-arm64",
        suffix: "-macos-arm64.app.zip",
    }
}

#[cfg(target_os = "linux")]
fn package() -> Package {
    if install_path().is_some() {
        return Package {
            target: "appimage",
            suffix: "-x86_64.AppImage",
        };
    }
    let marker = env::current_exe()
        .ok()
        .filter(|p| p == Path::new("/usr/bin/g3code"))
        .and_then(|_| fs::read_to_string("/usr/share/g3code/package").ok());
    match marker.as_deref().map(str::trim) {
        Some("debian") => Package {
            target: "debian",
            suffix: "_amd64.deb",
        },
        Some("rpm") => Package {
            target: "rpm",
            suffix: ".x86_64.rpm",
        },
        _ => Package {
            target: "linux-x86_64",
            suffix: "-x86_64-linux.tar.gz",
        },
    }
}

#[cfg(target_os = "linux")]
pub fn install_path() -> Option<PathBuf> {
    env::var_os("APPIMAGE")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute() && p.is_file() && !p.is_symlink())
}

#[cfg(target_os = "macos")]
pub fn install_path() -> Option<PathBuf> {
    let exe = env::current_exe().ok()?;
    let bundle = exe.ancestors().nth(3)?;
    (exe.ends_with("Contents/MacOS/g3code") && bundle.extension()? == "app")
        .then(|| bundle.to_owned())
}

fn allowed(url: &Url) -> bool {
    url.scheme() == "https"
        || (url.scheme() == "http"
            && match url.host() {
                Some(url::Host::Ipv4(ip)) => ip.is_loopback(),
                Some(url::Host::Ipv6(ip)) => ip.is_loopback(),
                Some(url::Host::Domain("localhost")) => true,
                _ => false,
            })
}

fn client() -> Result<Client> {
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
    Ok(Client::builder()
        .user_agent(concat!("g3code/", env!("CARGO_PKG_VERSION")))
        .connect_timeout(Duration::from_secs(10))
        .timeout(Duration::from_secs(30))
        .redirect_policy(redirect::Policy::custom(|attempt| {
            if !allowed(attempt.url()) || attempt.previous().len() >= 10 {
                attempt.error("Unsafe update redirect or too many redirects")
            } else {
                attempt.follow()
            }
        }))
        .build()?)
}

fn checked_url(raw: &str) -> Result<Url> {
    let url = Url::parse(raw)?;
    ensure!(allowed(&url), "Updates require HTTPS or loopback HTTP.");
    Ok(url)
}

async fn metadata(client: &Client, url: &str) -> Result<Option<Vec<u8>>> {
    let response = client.get(checked_url(url)?).send().await?;
    if response.status() == StatusCode::NOT_FOUND {
        return Ok(None);
    }
    let mut response = response.error_for_status()?;
    let mut body = vec![];
    while let Some(chunk) = response.chunk().await? {
        ensure!(
            body.len() + chunk.len() <= 8 << 20,
            "Release metadata is too large."
        );
        body.extend_from_slice(&chunk);
    }
    Ok(Some(body))
}

#[derive(Deserialize)]
struct Release {
    tag_name: String,
    assets: Vec<Asset>,
}

#[derive(Deserialize)]
struct Asset {
    name: String,
    browser_download_url: String,
}

async fn discover(client: &Client) -> Result<Manifest> {
    if let Ok(url) = env::var("G3CODE_UPDATE_MANIFEST_URL") {
        let bytes = metadata(client, &url)
            .await?
            .context("Update manifest not found.")?;
        return Ok(serde_json::from_slice(&bytes)?);
    }
    let package = package();
    let name = format!("g3code-update-{}.json", package.target);
    if let Some(bytes) = metadata(client, &format!("{RELEASES}/latest/download/{name}")).await? {
        return Ok(serde_json::from_slice(&bytes)?);
    }
    let bytes = metadata(client, &format!("{API}/latest"))
        .await?
        .context("No published release found.")?;
    let release: Release = serde_json::from_slice(&bytes)?;
    let asset = |name: &str| release.assets.iter().find(|a| a.name == name);
    if let Some(file) = asset(&name)
        && let Some(bytes) = metadata(client, &file.browser_download_url).await?
    {
        return Ok(serde_json::from_slice(&bytes)?);
    }
    let file = release
        .assets
        .iter()
        .find(|a| a.name.ends_with(package.suffix))
        .context("No release file for this platform.")?;
    let sums = asset("SHA256SUMS.txt")
        .or_else(|| asset("SHA256SUMS"))
        .context("This release has no checksums.")?;
    let bytes = metadata(client, &sums.browser_download_url)
        .await?
        .context("Missing checksums.")?;
    let sha256 = std::str::from_utf8(&bytes)?
        .lines()
        .find_map(|line| {
            let (hash, path) = line.split_once(char::is_whitespace)?;
            (path.trim().trim_start_matches('*') == file.name).then(|| hash.to_owned())
        })
        .context("Missing checksum for this release file.")?;
    Ok(Manifest {
        version: release.tag_name.trim_start_matches('v').to_owned(),
        url: file.browser_download_url.clone(),
        sha256,
    })
}

// SemVer precedence: numeric prerelease parts sort before labels, and the
// final release sorts after all of its prereleases. Ignore build metadata.
#[derive(PartialEq, Eq, PartialOrd, Ord)]
enum Part<'a> {
    Number(u64),
    Label(&'a str),
}

fn version(raw: &str) -> Result<([u64; 3], bool, Vec<Part<'_>>)> {
    let text = raw.split('+').next().unwrap_or_default();
    let (core, pre) = text
        .split_once('-')
        .map_or((text, None), |(a, b)| (a, Some(b)));
    let numbers = core
        .split('.')
        .map(str::parse::<u64>)
        .collect::<Result<Vec<_>, _>>()?;
    let core = numbers
        .try_into()
        .map_err(|_| anyhow::anyhow!("Invalid release version."))?;
    let mut parts = vec![];
    if let Some(pre) = pre {
        for item in pre.split('.') {
            ensure!(
                !item.is_empty() && item.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-'),
                "Invalid prerelease version."
            );
            parts.push(item.parse().map(Part::Number).unwrap_or(Part::Label(item)));
        }
    }
    Ok((core, pre.is_none(), parts))
}

pub async fn check() -> Result<State> {
    let manifest = discover(&client()?).await?;
    checked_url(&manifest.url)?;
    ensure!(
        manifest.sha256.len() == 64 && manifest.sha256.bytes().all(|v| v.is_ascii_hexdigit()),
        "Invalid SHA-256 checksum."
    );
    Ok(if version(&manifest.version)? > version(VERSION)? {
        State::Available(manifest)
    } else {
        State::UpToDate
    })
}

pub struct Prepared {
    dir: Option<tempfile::TempDir>,
    current: PathBuf,
    new: PathBuf,
}

pub async fn download(
    manifest: Manifest,
    progress: async_channel::Sender<State>,
) -> Result<Prepared> {
    let current = install_path().context("No replaceable installation.")?;
    let dir = tempfile::Builder::new()
        .prefix(STAGING_PREFIX)
        .permissions(fs::Permissions::from_mode(0o700))
        .tempdir_in(
            current
                .parent()
                .context("Missing installation directory.")?,
        )
        .context("The app folder must be writable. Move the app to a writable folder and retry.")?;
    let archive = dir.path().join("download");
    let mut response: Response = client()?
        .get(checked_url(&manifest.url)?)
        .timeout(Duration::from_secs(900))
        .send()
        .await?
        .error_for_status()?;
    let mut out = tokio::fs::File::create(&archive).await?;
    let total = response.content_length();
    let mut downloaded = 0;
    let mut hash = Sha256::new();
    let mut tick = Instant::now();
    while let Some(chunk) = response.chunk().await? {
        downloaded += chunk.len() as u64;
        ensure!(downloaded <= 2 << 30, "Update exceeds 2 GiB.");
        hash.update(&chunk);
        out.write_all(&chunk).await?;
        if tick.elapsed() > Duration::from_millis(100) || Some(downloaded) == total {
            progress
                .send(State::Downloading {
                    version: manifest.version.clone(),
                    downloaded,
                    total,
                })
                .await?;
            tick = Instant::now();
        }
    }
    out.flush().await?;
    drop(out);
    progress.send(State::Verifying(manifest.version)).await?;
    ensure!(
        format!("{:x}", hash.finalize()).eq_ignore_ascii_case(&manifest.sha256),
        "SHA-256 checksum mismatch. The download was discarded."
    );
    tokio::task::spawn_blocking(move || {
        #[cfg(target_os = "macos")]
        let new = extract(&archive, &current, dir.path())?;
        #[cfg(target_os = "linux")]
        let new = {
            fs::set_permissions(&archive, fs::Permissions::from_mode(0o755))?;
            archive
        };
        Ok(Prepared {
            dir: Some(dir),
            current,
            new,
        })
    })
    .await?
}

#[cfg(target_os = "macos")]
fn extract(archive: &Path, current: &Path, dir: &Path) -> Result<PathBuf> {
    ensure!(
        Command::new("/usr/bin/ditto")
            .args(["-x", "-k"])
            .arg(archive)
            .arg(dir)
            .status()?
            .success(),
        "Could not extract update."
    );
    let new = dir.join("G3 Code.app");
    ensure!(
        new.is_dir() && !new.is_symlink(),
        "Missing G3 Code.app in update."
    );
    let mut verify = Command::new("/usr/bin/codesign");
    verify.args(["--verify", "--deep", "--strict"]);
    let signature = Command::new("/usr/bin/codesign")
        .args(["-dv", "--verbose=4"])
        .arg(current)
        .output()?;
    let info = String::from_utf8_lossy(&signature.stderr);
    ensure!(
        signature.status.success(),
        "Could not identify the installed app's signature."
    );
    if !info.lines().any(|l| l == "Signature=adhoc") {
        ensure!(
            info.lines().any(|l| l == "TeamIdentifier=P2M3JQ4DR5"),
            "Unrecognized signing team."
        );
        verify.args(["-R", r#"=anchor apple generic and identifier "dev.g3code.Desktop" and certificate leaf[subject.OU] = "P2M3JQ4DR5" and certificate leaf[field.1.2.840.113635.100.6.1.13] exists"#]);
    }
    ensure!(
        verify.arg(&new).status()?.success(),
        "Update signature verification failed."
    );
    Ok(new)
}

// Only the lock is shared by local accounts. An exclusive flock on a
// read-only descriptor works on both supported platforms. The file never
// contains data, and the installer keeps the lock through G3's restart.
fn install_lock(parent: &Path, create: bool) -> Result<fs::File> {
    let path = parent.join(LOCK_FILE);
    let read_lock = || {
        fs::OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .open(&path)
    };
    let file = if create {
        match fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create_new(true)
            .mode(0o644)
            .open(&path)
        {
            Ok(file) => {
                file.set_permissions(fs::Permissions::from_mode(0o644))?;
                file
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => read_lock()?,
            Err(e) => return Err(e.into()),
        }
    } else {
        read_lock()?
    };
    ensure!(file.metadata()?.is_file(), "Invalid update lock.");
    file.try_lock()
        .context("Another update is still installing in this folder.")?;
    Ok(file)
}

fn owned_stage(dir: &Path) -> bool {
    dir.file_name()
        .is_some_and(|s| s.to_string_lossy().starts_with(STAGING_PREFIX))
        && dir.symlink_metadata().is_ok_and(|m| {
            m.is_dir() && m.mode() & 0o022 == 0
            // SAFETY: geteuid takes no arguments.
            && m.uid() == unsafe { libc::geteuid() }
        })
}

fn private_stage(dir: &Path) -> bool {
    owned_stage(dir) && dir.symlink_metadata().is_ok_and(|m| m.mode() & 0o077 == 0)
}

// A force-killed installer cannot run its exit trap. Record the file
// identities before swapping, so a successful launch can safely recognize
// that exact update. A folder name alone never authorizes deleting a backup.
fn receipt(dir: &Path, new: &Path, old: &Path) -> std::io::Result<String> {
    let identity = |path: &Path| path.symlink_metadata().map(|m| (m.dev(), m.ino()));
    Ok(format!(
        "{:?} {:?} {:?}",
        identity(dir)?,
        identity(new)?,
        identity(old)?
    ))
}

fn clean_interrupted(app: &Path) -> Result<()> {
    let parent = app.parent().context("Missing installation folder.")?;
    let _lock = install_lock(parent, false)?;
    for entry in fs::read_dir(parent)?.flatten() {
        let dir = entry.path();
        if private_stage(&dir)
            && let Ok(expected) = receipt(&dir, app, &dir.join("previous"))
            && dir
                .join("install-id")
                .symlink_metadata()
                .is_ok_and(|m| m.is_file() && m.len() == expected.len() as u64)
            && let Ok(record) = fs::read_to_string(dir.join("install-id"))
            && expected == record
        {
            let _ = fs::remove_dir_all(dir);
        }
    }
    Ok(())
}

impl Prepared {
    pub fn install(&mut self, base: &Path) -> Result<()> {
        use std::os::unix::process::CommandExt;

        let dir = self.dir.as_ref().context("Prepared update is missing.")?;
        // The advisory lock survives the old desktop via the installer's
        // stdin. The OS releases it on any exit, including a forced quit.
        let lock = install_lock(
            dir.path()
                .parent()
                .context("Missing installation folder.")?,
            true,
        )?;
        ensure!(
            private_stage(dir.path()),
            "Invalid update staging directory."
        );
        let id = receipt(dir.path(), &self.new, &self.current)?;
        use std::io::Write;
        fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o600)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .open(dir.path().join("install-id"))?
            .write_all(id.as_bytes())?;
        let mut installer = Command::new("/bin/sh");
        // SAFETY: setsid is async-signal-safe and uses no shared state.
        unsafe {
            installer.pre_exec(|| {
                if libc::setsid() == -1 {
                    return Err(std::io::Error::last_os_error());
                }
                Ok(())
            });
        }
        installer
            .args(["-c", include_str!("updater/install.sh"), "g3code-installer"])
            .arg(std::process::id().to_string())
            .arg(&self.current)
            .arg(&self.new)
            .arg(dir.path())
            .arg(base)
            .arg(env::consts::OS)
            .stdin(Stdio::from(lock))
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()?;
        if let Some(dir) = self.dir.take() {
            let _ = dir.keep();
        }
        Ok(())
    }
}

fn pending_dir(app: &Path) -> Option<PathBuf> {
    let dir = PathBuf::from(env::var_os("G3CODE_UPDATE_PENDING")?);
    // Older installers created owner-writable, world-readable directories.
    // They still need the startup acknowledgement when upgrading to G3.
    (dir.parent() == app.parent() && owned_stage(&dir)).then_some(dir)
}

pub fn register_startup() {
    let Some(dir) = install_path().and_then(|app| pending_dir(&app)) else {
        return;
    };
    if !private_stage(&dir) || !dir.join("pending").is_file() {
        return;
    }
    #[cfg(target_os = "macos")]
    if let Ok(mut file) = fs::File::create_new(dir.join("pid")) {
        use std::io::Write;
        let _ = writeln!(file, "{}", std::process::id());
    }
    // The installer's async shell job ignores SIGINT across exec. Restore
    // normal Ctrl-C handling before starting workers or their child processes.
    #[cfg(target_os = "linux")]
    // SAFETY: single-threaded startup, installing the platform default handler.
    unsafe {
        libc::signal(libc::SIGINT, libc::SIG_DFL);
    }
}

pub fn confirm_startup() {
    let Some(app) = install_path() else { return };
    if let Some(dir) = pending_dir(&app) {
        let _ = fs::remove_file(dir.join("pending"));
    }
    // A running installer owns cleanup. Attempt recovery off the UI thread
    // only after this installation has actually opened a window.
    let _ = std::thread::Builder::new().spawn(move || {
        let _ = clean_interrupted(&app);
    });
}
