//! The SSH session is the credential. Discover the remote platform, copy a
//! matching server if necessary, and speak the native protocol on stdio.
use super::*;
use anyhow::ensure;
use sha2::{Digest, Sha256};
use tokio::{io::AsyncWriteExt, process::Command as Process};
use tokio_util::codec::{FramedRead, FramedWrite, LinesCodec};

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
        return Ok(r#"if command -v g3-server >/dev/null; then exec g3-server --ssh-stdio; else exec "/Applications/G3 Code.app/Contents/MacOS/g3-server" --ssh-stdio; fi"#.into());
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
    // SSH non-interactive shells often omit Homebrew and user-installed
    // providers. Use the desktop launcher's search path on the remote host.
    let start = format!(
        r#"export PATH="$HOME/.local/bin:$HOME/.cargo/bin:/opt/homebrew/bin:/usr/local/bin:$PATH"
exec {path} --ssh-stdio"#
    );
    Ok(format!("exec sh -c {}", shlex::try_quote(&start)?))
}

pub(super) async fn connect(
    target: Endpoint,
    requests: Receiver<Command>,
    events: Sender<Reply>,
) -> Result<()> {
    let run = prepare(&target).await?;
    let mut child = command(&target)
        .arg(run)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    let mut outgoing = FramedWrite::new(child.stdin.take().unwrap(), LinesCodec::new());
    let mut incoming = FramedRead::new(
        child.stdout.take().unwrap(),
        LinesCodec::new_with_max_length(64 << 20),
    );
    let mut stderr = child.stderr.take().unwrap();
    let diagnostic = tokio::spawn(async move {
        use tokio::io::AsyncReadExt;
        let mut buf = [0; 2048];
        let n = stderr.read(&mut buf).await.unwrap_or(0);
        let _ = tokio::io::copy(&mut stderr, &mut tokio::io::sink()).await;
        String::from_utf8_lossy(&buf[..n]).trim().to_owned()
    });
    loop {
        tokio::select! {
            req = requests.recv() => {
                let Ok(cmd) = req else {return Ok(())};
                outgoing.send(serde_json::to_string(&cmd)?).await?;
            }
            line = incoming.next() => {
                let Some(line) = line else {
                    let reason = tokio::time::timeout(Duration::from_secs(1), diagnostic)
                        .await.ok().and_then(Result::ok).unwrap_or_default();
                    bail!("The SSH server stopped. {reason}")
                };
                events.send(serde_json::from_str(&line?)?).await?;
            }
        }
    }
}
