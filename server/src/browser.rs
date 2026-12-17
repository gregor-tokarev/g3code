// The browser is a child process with one private socket. It never listens on
// a port, reads an existing Chrome profile, or attaches to a running session.
use anyhow::{Result, bail, ensure};
use nix::libc;
use serde_json::{Value, json};
use std::{
    os::{
        fd::{AsRawFd, FromRawFd, OwnedFd},
        unix::{fs::DirBuilderExt, net::UnixStream},
    },
    path::Path,
    process::Stdio,
};
use tokio::{
    io::AsyncWriteExt,
    net::unix::OwnedWriteHalf,
    process::{Child, Command},
};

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
) -> Result<(Child, tokio::net::UnixStream)> {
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
    let (parent, child) = UnixStream::pair()?;
    parent.set_nonblocking(true)?;
    // Keep the original endpoint clear of the two descriptors expected by
    // Chromium. Only the duplicates survive exec. dup2 is async-signal-safe.
    let fd = unsafe { libc::fcntl(child.as_raw_fd(), libc::F_DUPFD_CLOEXEC, 5) };
    if fd < 0 {
        return Err(std::io::Error::last_os_error().into());
    }
    // SAFETY: fcntl returned a new descriptor and this is its sole owner.
    let endpoint = unsafe { OwnedFd::from_raw_fd(fd) };
    let browsers: Vec<std::path::PathBuf> = if cfg!(target_os = "macos") {
        // Chrome can be installed just for the current user.
        let apps = std::iter::once(std::path::PathBuf::from("/Applications"))
            .chain(dirs::home_dir().map(|d| d.join("Applications")));
        apps.flat_map(|base| {
            ["Google Chrome", "Chromium", "Google Chrome for Testing"]
                .map(|name| base.join(format!("{name}.app/Contents/MacOS/{name}")))
        })
        .collect()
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
        let raw = endpoint.as_raw_fd();
        // SAFETY: endpoint stays alive across spawn. The child only copies
        // descriptors, without allocation or locking before exec.
        unsafe {
            cmd.pre_exec(move || {
                if libc::dup2(raw, 3) < 0 || libc::dup2(raw, 4) < 0 {
                    return Err(std::io::Error::last_os_error());
                }
                Ok(())
            });
        }
        match cmd.spawn() {
            Ok(process) => return Ok((process, tokio::net::UnixStream::from_std(parent)?)),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(e) => return Err(e.into()),
        }
    }
    bail!("Install Google Chrome or Chromium to open a browser tab.")
}

pub struct Pipe {
    pub out: OwnedWriteHalf,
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
