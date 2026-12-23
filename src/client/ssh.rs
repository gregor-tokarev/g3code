//! The SSH session is the credential. Discover the remote platform, copy a
//! matching server if necessary, and speak the native protocol on stdio.
use super::*;
use anyhow::ensure;
use sha2::{Digest, Sha256};
use std::sync::{Arc, Mutex, MutexGuard};
use tokio::{io::AsyncWriteExt, process::Command as Process};
use tokio_util::codec::{FramedRead, FramedWrite, LinesCodec};

// Sending and cutting over to a new transport must be mutually exclusive.
// A command with unknown delivery must never be replayed on reconnect.
#[derive(Clone, Default)]
pub(super) struct Gate(Arc<Mutex<State>>);

#[derive(Default, PartialEq)]
pub(super) enum State {
    #[default]
    Online,
    Retrying,
    Closed(String),
}

impl Gate {
    pub(super) fn online(&self) -> Result<MutexGuard<'_, State>> {
        let state = self.0.lock().unwrap();
        ensure!(
            *state == State::Online,
            "SSH disconnected. Wait for the host to reconnect."
        );
        Ok(state)
    }

    pub(super) fn close(&self, reason: String) {
        *self.0.lock().unwrap() = State::Closed(reason);
    }

    pub(super) fn failure(&self) -> Option<String> {
        match &*self.0.lock().unwrap() {
            State::Closed(reason) => Some(reason.clone()),
            _ => None,
        }
    }

    pub(super) fn retrying(&self) -> bool {
        *self.0.lock().unwrap() == State::Retrying
    }
}

pub(super) fn check_version(state: &g3_server::Snapshot) -> Result<()> {
    // Version zero is the earlier desktop protocol. New optional commands
    // have capability flags. A patch release needn't interrupt scheduled work.
    ensure!(
        matches!(state.local_protocol, 0 | g3_server::LOCAL_PROTOCOL_VERSION),
        "G3 Code {} on this host uses an incompatible protocol. Update G3 Code on both devices and reconnect.",
        state.server_version
    );
    Ok(())
}

fn permanent(error: &anyhow::Error) -> bool {
    let reason = format!("{error:#}").to_lowercase();
    [
        "permission denied",
        "authentication failed",
        "too many authentication failures",
        "host key verification failed",
        "remote host identification has changed",
        "host key has changed",
        "no matching host key",
        "no supported authentication methods",
        "bad configuration option",
        "needs linux or apple silicon",
        "database disk image is malformed",
        "unsafe server directory",
    ]
    .iter()
    .any(|pattern| reason.contains(pattern))
}

fn command(target: &Endpoint) -> Process {
    let Endpoint::Ssh {
        host,
        username,
        port,
    } = target
    else {
        unreachable!()
    };
    let mut ssh = Process::new("ssh");
    ssh.kill_on_drop(true)
        .env_remove("G3_TOKEN")
        .env_remove("G3_READ_TOKEN")
        .args([
            "-T",
            "-o",
            "BatchMode=yes",
            "-o",
            "StrictHostKeyChecking=yes",
            "-o",
            "ConnectTimeout=10",
            "-o",
            "ServerAliveInterval=15",
            "-o",
            "ServerAliveCountMax=3",
        ]);
    if !username.is_empty() {
        ssh.arg("-l").arg(username);
    }
    if let Some(port) = port {
        ssh.arg("-p").arg(port.to_string());
    }
    ssh.arg("--").arg(host);
    ssh
}

async fn prepare(target: &Endpoint) -> Result<String> {
    let probe = command(target)
        .arg("uname -sm")
        .output()
        .await
        .context("Could not start SSH")?;
    ensure!(
        probe.status.success(),
        "SSH connection failed. {}",
        String::from_utf8_lossy(&probe.stderr).trim()
    );
    let (os, arch) = match String::from_utf8_lossy(&probe.stdout).trim() {
        "Darwin arm64" => ("macos", "aarch64"),
        "Linux x86_64" => ("linux", "x86_64"),
        "Linux aarch64" => ("linux", "aarch64"),
        _ => bail!("This host needs Linux or Apple Silicon macOS."),
    };
    let exe = std::env::current_exe()?;
    let bin = exe.parent().context("Missing application folder")?;
    let runtime = if (os, arch) == (std::env::consts::OS, std::env::consts::ARCH) {
        bin.join("g3-server")
    } else {
        let name = format!("g3-server-{os}-{arch}");
        let packaged = bin.join("../Resources").join(&name);
        if packaged.is_file() {
            packaged
        } else if bin.join(&name).is_file() {
            bin.join(&name)
        } else {
            bin.join("../lib/g3code").join(&name)
        }
    };
    if !runtime.is_file() {
        let mac_app = if os == "macos" {
            r#"
if [ -x "/Applications/G3 Code.app/Contents/MacOS/g3-server" ]; then
    exec "/Applications/G3 Code.app/Contents/MacOS/g3-server" --ssh-stdio
fi"#
        } else {
            ""
        };
        let fallback = format!(
            r#"if command -v g3-server >/dev/null 2>&1; then
    exec g3-server --ssh-stdio
fi
for cand in "$HOME/.local/bin/g3-server" "$HOME/.cargo/bin/g3-server" /opt/homebrew/bin/g3-server /usr/local/bin/g3-server /usr/bin/g3-server; do
    if [ -x "$cand" ]; then
        exec "$cand" --ssh-stdio
    fi
done
latest=$(ls -1t "$HOME/.g3code/runtime"/server-* 2>/dev/null | head -n 1 || true)
if [ -n "$latest" ] && [ -x "$latest" ]; then
    exec "$latest" --ssh-stdio
fi{mac_app}
printf 'Could not find g3-server for {os}/{arch} on this remote host.\n' >&2
exit 127"#
        );
        return Ok(format!("exec sh -c {}", shlex::try_quote(&fallback)?));
    }
    let bytes = tokio::fs::read(runtime).await?;
    let digest = format!("{:x}", Sha256::digest(&bytes));
    let dir = r#""$HOME"/.g3code/runtime"#;
    let path = format!("{dir}/server-{digest}");
    let check = if os == "macos" {
        "shasum -a 256"
    } else {
        "sha256sum"
    };
    // The only interpolation is a locally computed hex digest and fixed
    // literals. A partial transfer cannot replace a runnable binary.
    let install = format!(
        r#"set -eu
umask 077
mkdir -p {dir}
if [ -x {path} ] && [ "$({check} < {path} | cut -d ' ' -f1)" = {digest} ]; then exit 0; fi
tmp=$(mktemp {dir}/.install.XXXXXXXX)
trap 'rm -f "$tmp"' EXIT
printf 'upload\n'
cat > "$tmp"
[ "$({check} < "$tmp" | cut -d ' ' -f1)" = {digest} ]
chmod 700 "$tmp"
mv -f "$tmp" {path}"#
    );
    let mut transfer = command(target)
        .arg(format!("sh -c {}", shlex::try_quote(&install)?))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    let mut out = FramedRead::new(
        transfer.stdout.take().unwrap(),
        LinesCodec::new_with_max_length(512),
    );
    let mut input = transfer.stdin.take().unwrap();
    if let Some(line) = out.next().await {
        ensure!(line? == "upload", "Unexpected SSH banner during setup.");
        input.write_all(&bytes).await?;
    }
    drop(input);
    let result = transfer.wait_with_output().await?;
    ensure!(
        result.status.success(),
        "Could not install the server over SSH. {}",
        String::from_utf8_lossy(&result.stderr).trim()
    );
    // Let g3-server's own startup env hydration capture the remote login shell
    // PATH and provider variables rather than mutating PATH prematurely here.
    let start = format!(r#"exec {path} --ssh-stdio"#);
    Ok(format!("exec sh -c {}", shlex::try_quote(&start)?))
}

struct Tunnel {
    _child: tokio::process::Child,
    outgoing: FramedWrite<tokio::process::ChildStdin, LinesCodec>,
    incoming: FramedRead<tokio::process::ChildStdout, LinesCodec>,
    diagnostic: tokio::task::JoinHandle<String>,
}

impl Drop for Tunnel {
    fn drop(&mut self) {
        self.diagnostic.abort();
    }
}

async fn open(target: &Endpoint) -> Result<Tunnel> {
    let run = prepare(target).await?;
    let mut child = command(target)
        .arg(run)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    let outgoing = FramedWrite::new(child.stdin.take().unwrap(), LinesCodec::new());
    let incoming = FramedRead::new(
        child.stdout.take().unwrap(),
        LinesCodec::new_with_max_length(64 << 20),
    );
    let mut stderr = child.stderr.take().unwrap();
    let diagnostic = tokio::spawn(async move {
        use tokio::io::AsyncReadExt;
        let mut buf = Vec::new();
        let _ = (&mut stderr).take(8192).read_to_end(&mut buf).await;
        let _ = tokio::io::copy(&mut stderr, &mut tokio::io::sink()).await;
        String::from_utf8_lossy(&buf).trim().to_owned()
    });
    Ok(Tunnel {
        _child: child,
        outgoing,
        incoming,
        diagnostic,
    })
}

impl Tunnel {
    async fn receive(&mut self) -> Result<Reply> {
        let Some(line) = self.incoming.next().await else {
            let reason = tokio::time::timeout(Duration::from_secs(1), &mut self.diagnostic)
                .await
                .ok()
                .and_then(Result::ok)
                .unwrap_or_default();
            bail!("The SSH connection closed. {reason}")
        };
        Ok(serde_json::from_str(&line?)?)
    }

    async fn relay(&mut self, requests: &Receiver<Command>, events: &Sender<Reply>) -> Result<()> {
        loop {
            tokio::select! {
                req = requests.recv() => {
                    let Ok(cmd) = req else {return Ok(())};
                    self.outgoing.send(serde_json::to_string(&cmd)?).await?;
                }
                reply = self.receive() => {
                    let reply = reply?;
                    events.send(reply).await?;
                }
            }
        }
    }
}

async fn reopen(target: &Endpoint) -> Result<(Tunnel, Event)> {
    let mut tunnel = open(target).await?;
    tunnel
        .outgoing
        .send(serde_json::to_string(&Command {
            serial: 0,
            request: Request::Snapshot,
        })?)
        .await?;
    loop {
        let reply = tunnel.receive().await?;
        if reply.serial == Some(0) {
            return Ok((tunnel, reply.event));
        }
    }
}

pub(super) async fn connect(
    target: Endpoint,
    requests: Receiver<Command>,
    events: Sender<Reply>,
    gate: Gate,
) -> Result<()> {
    // Confirm the host before allowing even the first queued command through.
    let (mut tunnel, initial) = reopen(&target).await?;
    let expected = match initial {
        Event::Resync(state, _) | Event::Snapshot(state) => {
            check_version(&state)?;
            ensure!(
                !state.environment_id.is_nil() && state.client_scopes.is_none(),
                "Invalid SSH workspace."
            );
            state.environment_id
        }
        _ => bail!("The SSH host did not return a workspace."),
    };
    loop {
        let Err(error) = tunnel.relay(&requests, &events).await else {
            return Ok(());
        };
        if permanent(&error) {
            return Err(error);
        }
        drop(tunnel);
        *gate.0.lock().unwrap() = State::Retrying;
        while requests.try_recv().is_ok() {}
        events
            .send(Reply {
                serial: None,
                event: Event::Disconnected(format!("{error:#}")),
            })
            .await?;
        let mut delay = 1;
        let (fresh, event) = loop {
            // No sender can enqueue an operation while the gate is shut.
            // Closing the host in Settings also cancels an in-flight retry.
            let attempt = tokio::select! {
                _ = requests.recv() => return Ok(()),
                result = async {
                    tokio::time::sleep(Duration::from_secs(delay)).await;
                    tokio::time::timeout(Duration::from_secs(90), reopen(&target)).await
                } => result,
            };
            match attempt {
                Ok(Ok(connection)) => break connection,
                Ok(Err(error)) if permanent(&error) => return Err(error),
                _ => {}
            }
            delay = (delay * 2).min(30);
        };
        let (state, questions) = match event {
            Event::Resync(state, questions) => (state, questions),
            Event::Snapshot(state) => {
                check_version(&state)?;
                bail!(
                    "This host cannot recover pending questions automatically. Update the host and reconnect."
                )
            }
            _ => bail!("The SSH host did not return a workspace."),
        };
        check_version(&state)?;
        ensure!(
            state.environment_id == expected && state.client_scopes.is_none(),
            "The SSH host points to a different workspace. Check the host before reconnecting."
        );
        tunnel = fresh;
        *gate.0.lock().unwrap() = State::Online;
        events
            .send(Reply {
                serial: None,
                event: Event::Resync(state, questions),
            })
            .await?;
    }
}
