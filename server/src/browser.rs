// The browser is a child process connected over private anonymous pipes (fd 3/4).
// It never listens on a port, reads an existing Chrome profile, or attaches to a running session.
use anyhow::{Result, bail, ensure};
use nix::libc;
use serde_json::{Value, json};
use std::{
    os::{
        fd::{AsRawFd, FromRawFd, OwnedFd},
        unix::fs::DirBuilderExt,
    },
    path::Path,
    process::Stdio,
};
use tokio::{
    io::AsyncWriteExt,
    net::unix::pipe::{Receiver as PipeReader, Sender as PipeWriter},
    process::{Child, Command},
};

pub type Reader = PipeReader;
pub type Writer = PipeWriter;

fn make_pipe() -> Result<(OwnedFd, OwnedFd)> {
    let mut fds = [0 as libc::c_int; 2];
    if unsafe { libc::pipe(fds.as_mut_ptr()) } != 0 {
        return Err(std::io::Error::last_os_error().into());
    }
    // SAFETY: pipe() initialized both descriptors and we take unique ownership.
    let read = unsafe { OwnedFd::from_raw_fd(fds[0]) };
    let write = unsafe { OwnedFd::from_raw_fd(fds[1]) };
    for fd in [&read, &write] {
        let flags = unsafe { libc::fcntl(fd.as_raw_fd(), libc::F_GETFD) };
        if flags < 0 || unsafe { libc::fcntl(fd.as_raw_fd(), libc::F_SETFD, flags | libc::FD_CLOEXEC) } < 0 {
            return Err(std::io::Error::last_os_error().into());
        }
    }
    Ok((read, write))
}

fn dup_high_cloexec(fd: &OwnedFd) -> Result<OwnedFd> {
    let dup = unsafe { libc::fcntl(fd.as_raw_fd(), libc::F_DUPFD_CLOEXEC, 5) };
    if dup < 0 {
        return Err(std::io::Error::last_os_error().into());
    }
    // SAFETY: fcntl returned a fresh descriptor owned solely by us.
    Ok(unsafe { OwnedFd::from_raw_fd(dup) })
}

fn set_nonblocking(fd: &OwnedFd) -> Result<()> {
    let flags = unsafe { libc::fcntl(fd.as_raw_fd(), libc::F_GETFL) };
    if flags < 0 || unsafe { libc::fcntl(fd.as_raw_fd(), libc::F_SETFL, flags | libc::O_NONBLOCK) } < 0 {
        return Err(std::io::Error::last_os_error().into());
    }
    Ok(())
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Surface {
    Browser,
    Document,
    Diagram,
}

pub fn start(
    profile: &Path,
    dark: bool,
    incognito: bool,
    surface: Surface,
) -> Result<(Child, Reader, Writer)> {
    ensure!(
        profile.is_absolute()
            && !profile.is_symlink()
            && profile.parent().is_some_and(|p| !p.is_symlink()),
        "Choose a private browser profile."
    );
    std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(profile)?;
    let (child_in, parent_out) = make_pipe()?;
    let (parent_in, child_out) = make_pipe()?;
    set_nonblocking(&parent_in)?;
    set_nonblocking(&parent_out)?;
    // Keep the child pipe descriptors >= 5 so dup2(..., 3/4) cannot collide.
    let child_in = dup_high_cloexec(&child_in)?;
    let child_out = dup_high_cloexec(&child_out)?;
    let browsers: Vec<std::path::PathBuf> = if cfg!(target_os = "macos") {
        // Chrome can be installed system-wide, per-user, or in browser automation caches.
        let mut list: Vec<std::path::PathBuf> = std::iter::once(std::path::PathBuf::from("/Applications"))
            .chain(dirs::home_dir().map(|d| d.join("Applications")))
            .flat_map(|base| {
                [
                    "Google Chrome",
                    "Chromium",
                    "Google Chrome for Testing",
                    "Brave Browser",
                    "Microsoft Edge",
                ]
                .map(|name| base.join(format!("{name}.app/Contents/MacOS/{name}")))
            })
            .collect();
        if let Some(home) = dirs::home_dir() {
            for cache in [
                home.join(".agent-browser/browsers"),
                home.join(".cache/puppeteer/chrome"),
            ] {
                if let Ok(entries) = std::fs::read_dir(&cache) {
                    let mut dirs: Vec<_> = entries.flatten().map(|e| e.path()).collect();
                    dirs.sort();
                    dirs.reverse();
                    for dir in dirs {
                        for rel in [
                            "Google Chrome for Testing.app/Contents/MacOS/Google Chrome for Testing",
                            "chrome-mac-arm64/Google Chrome for Testing.app/Contents/MacOS/Google Chrome for Testing",
                            "chrome-mac-x64/Google Chrome for Testing.app/Contents/MacOS/Google Chrome for Testing",
                        ] {
                            let bin = dir.join(rel);
                            if bin.is_file() {
                                list.push(bin);
                            }
                        }
                    }
                }
            }
        }
        list
    } else {
        [
            "/opt/google/chrome/chrome",
            "google-chrome",
            "chromium",
            "chromium-browser",
        ]
        .into_iter()
        .map(Into::into)
        .collect()
    };
    for bin in browsers {
        let mut cmd = Command::new(bin);
        cmd.arg(format!("--user-data-dir={}", profile.display()))
            .args([
                "--headless=new",
                "--remote-debugging-pipe",
                "--no-first-run",
                "--no-default-browser-check",
                "--disable-background-networking",
                "--disable-sync",
                "--disable-extensions",
                "--disable-component-update",
                "--disable-default-apps",
                "--disable-dev-shm-usage",
                "--password-store=basic",
                "--use-mock-keychain",
            ])
            .env_remove("G3_TOKEN")
            .env_remove("G3_READ_TOKEN")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .kill_on_drop(true);
        if surface == Surface::Diagram {
            // The raster may be scaled and composited over a different
            // background. Keep subpixel text for ordinary HTML documents.
            cmd.arg("--disable-lcd-text");
        }
        if surface != Surface::Browser {
            cmd.args([
                "--disable-background-timer-throttling",
                "--disable-client-side-phishing-detection",
                "--disable-domain-reliability",
                "--disable-breakpad",
                "--host-resolver-rules=MAP * ~NOTFOUND",
                "--force-webrtc-ip-handling-policy=disable_non_proxied_udp",
            ]);
        }
        if dark {
            cmd.arg("--force-dark-mode");
        }
        if incognito {
            cmd.arg("--incognito");
        }
        cmd.arg("about:blank");
        let raw_in = child_in.as_raw_fd();
        let raw_out = child_out.as_raw_fd();
        // SAFETY: both descriptors stay alive across spawn; dup2 clears FD_CLOEXEC
        // on fds 3 and 4 without allocating or locking before exec.
        unsafe {
            cmd.pre_exec(move || {
                if libc::dup2(raw_in, 3) < 0 || libc::dup2(raw_out, 4) < 0 {
                    return Err(std::io::Error::last_os_error());
                }
                Ok(())
            });
        }
        match cmd.spawn() {
            Ok(process) => {
                let reader = PipeReader::from_owned_fd(parent_in)?;
                let writer = PipeWriter::from_owned_fd(parent_out)?;
                return Ok((process, reader, writer));
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(e) => return Err(e.into()),
        }
    }
    bail!("Install Google Chrome or Chromium to open a browser tab.")
}

pub struct Pipe {
    pub out: Writer,
    pub id: u64,
    pub session: Option<String>,
}
impl Pipe {
    pub async fn send(&mut self, method: &str, params: Value) -> Result<u64> {
        self.id += 1;
        let mut packet = json!({"id":self.id,"method":method,"params":params});
        if let Some(s) = &self.session {
            packet["sessionId"] = json!(s);
        }
        let mut bytes = serde_json::to_vec(&packet)?;
        bytes.push(0);
        self.out.write_all(&bytes).await?;
        Ok(self.id)
    }
    pub async fn viewport(&mut self, v: Viewport) -> Result<()> {
        self.send(
            "Emulation.setDeviceMetricsOverride",
            json!({"width":v.width,"height":v.height,"deviceScaleFactor":1,"mobile":false}),
        )
        .await?;
        let features=v.dark.map(|dark|json!([{"name":"prefers-color-scheme","value":if dark{"dark"}else{"light"}}])).unwrap_or_else(||json!([]));
        self.send("Emulation.setEmulatedMedia", json!({"features":features}))
            .await?;
        Ok(())
    }
}

#[derive(Clone, Copy, PartialEq)]
pub struct Viewport {
    pub width: u32,
    pub height: u32,
    pub dark: Option<bool>,
}
