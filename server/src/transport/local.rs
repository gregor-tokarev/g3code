//! Local transport for an authenticated SSH session. No TCP port, browser or
//! shared login secret is involved. Only the workspace owner can reuse it.
use super::{
    Command, Connection, Reply, Server,
    pairing::{DesktopAccess, LocalInvites},
};
use anyhow::{Context, Result, ensure};
use futures_util::{SinkExt, StreamExt};
use std::sync::{Arc, Mutex};
use std::{
    io,
    os::unix::fs::{MetadataExt, PermissionsExt, symlink},
    path::{Path, PathBuf},
    process::Stdio,
    time::Duration,
};
use tokio::{
    io::{AsyncRead, AsyncWrite},
    net::{UnixListener, UnixStream},
    task::JoinSet,
};
use tokio_util::codec::{FramedRead, FramedWrite, LinesCodec};

async fn session(
    server: Server,
    io: impl AsyncRead + AsyncWrite + Unpin,
    invites: Option<Arc<Mutex<LocalInvites>>>,
) -> Result<()> {
    let (rx, tx) = tokio::io::split(io);
    let mut input = FramedRead::new(rx, LinesCodec::new_with_max_length(16 << 20));
    let mut output = FramedWrite::new(tx, LinesCodec::new());
    let mut connection = Connection::new(server.clone());
    loop {
        let reply = tokio::select! {
            line = input.next() => {
                let Some(line) = line else {return Ok(())};
                let cmd: Command = serde_json::from_str(&line?)?;
                if cmd.serial == 0 && matches!(cmd.request, crate::Request::Snapshot) {
                    // Serial zero is reserved for the SSH reconnect handshake.
                    // Subscribe and take the snapshot under the same engine lock.
                    Reply { serial: Some(0), event: server.resync(&mut connection.events) }
                } else if let Some(invites)=&invites && let crate::Request::Link(crate::LinkRequest::Access(action))=cmd.request {
                    Reply::result(cmd.serial,invites.lock().unwrap().manage(&server,action))
                } else {
                    let Some(reply) = connection.dispatch(cmd).await else { continue };
                    reply
                }
            }
            reply = connection.next_reply() => reply
        };
        output.send(serde_json::to_string(&reply)?).await?;
    }
}

pub fn owner() -> u32 {
    nix::unistd::Uid::effective().as_raw()
}

// macOS sun_path is only 104 bytes. The alias is private and lives just
// through bind/connect. The socket itself stays in the locked data directory.
pub(crate) fn short_socket_path(path: &Path) -> io::Result<(PathBuf, Option<tempfile::TempDir>)> {
    if path.as_os_str().len() < 104 {
        return Ok((path.to_owned(), None));
    }
    let dir = tempfile::Builder::new()
        .prefix("")
        .permissions(std::fs::Permissions::from_mode(0o700))
        .tempdir_in("/tmp")?;
    let alias = dir.path().join("s");
    let parent = path.parent().ok_or(io::ErrorKind::InvalidInput)?;
    symlink(std::path::absolute(parent)?, &alias)?;
    Ok((
        alias.join(path.file_name().ok_or(io::ErrorKind::InvalidInput)?),
        Some(dir),
    ))
}

pub async fn connect(root: &Path) -> io::Result<UnixStream> {
    let (path, _alias) = short_socket_path(&root.join("desktop.sock"))?;
    UnixStream::connect(path).await
}

// Only the holder of the data directory lock may replace a stale socket.
pub fn listen(server: Server, root: &Path) -> Result<JoinSet<()>> {
    listen_with_sharing(server, root, None)
}

pub fn listen_with_sharing(
    server: Server,
    root: &Path,
    desktop: Option<&DesktopAccess>,
) -> Result<JoinSet<()>> {
    listen_local(server, root, desktop, false)
}

fn listen_local(
    server: Server,
    root: &Path,
    desktop: Option<&DesktopAccess>,
    ssh_worker: bool,
) -> Result<JoinSet<()>> {
    let directory = std::fs::metadata(root)?;
    ensure!(
        directory.uid() == owner() && directory.mode() & 0o022 == 0,
        "Unsafe server directory"
    );
    let path = root.join("desktop.sock");
    if let Ok(old) = std::fs::symlink_metadata(&path) {
        use std::os::unix::fs::FileTypeExt;
        ensure!(
            old.file_type().is_socket() && old.uid() == owner(),
            "Unexpected file at the socket location"
        );
        std::fs::remove_file(&path)?;
    }
    let (path, _alias) = short_socket_path(&path)?;
    let listener = UnixListener::bind(path)?;
    let invites = Arc::new(Mutex::new(LocalInvites::new(desktop)));
    let mut tasks = JoinSet::new();
    tasks.spawn(async move {
        let mut sessions = JoinSet::new();
        let mut idle = tokio::time::Instant::now();
        let mut check = tokio::time::interval(Duration::from_secs(5));
        loop {
            tokio::select! {
                biased;
                Ok((io,_)) = listener.accept() => {
                    if io.peer_cred().is_ok_and(|peer| peer.uid() == owner()) {
                        sessions.spawn(session(server.clone(), io,Some(invites.clone())));
                    }
                }
                Some(_) = sessions.join_next() => { idle = tokio::time::Instant::now(); }
                _ = check.tick(), if ssh_worker && sessions.is_empty() => {
                    let paired = invites.lock().unwrap().active();
                    let e = server.inner.lock().unwrap();
                    if paired || server.git_in_progress() || !e.runs.is_empty() || !e.busy.is_empty() || !e.setting_up.is_empty()
                        || !e.remote_delegations.is_empty() || !e.preparing_delegations.is_empty()
                        || !e.titles.is_empty() || e.workflows.has_live_work()
                        || e.state.threads.iter().any(|t| t.limit_resume.is_some()
                            || t.tasks.iter().any(|task| task.next.is_some())) {
                        idle = tokio::time::Instant::now();
                    } else if idle.elapsed() >= Duration::from_secs(60) {
                        break;
                    }
                }
                else => break
            }
        }
    });
    Ok(tasks)
}

const WORKER_LOCK: &str = "ssh-worker.lock";

/// A desktop opened on this host can attach to the SSH engine while it
/// owns the workspace. An old marker after a crash does not imply ownership.
pub fn has_ssh_worker(root: &Path) -> bool {
    std::fs::File::open(root.join(WORKER_LOCK))
        .is_ok_and(|file| matches!(file.try_lock(), Err(std::fs::TryLockError::WouldBlock)))
}

pub async fn ssh_worker(root: PathBuf) -> Result<()> {
    let server = Server::open(root.clone())?;
    let marker = std::fs::File::options()
        .create(true)
        .truncate(false)
        .write(true)
        .open(root.join(WORKER_LOCK))?;
    marker.try_lock()?;
    let mut listener = listen_local(server.clone(), &root, None, true)?;
    server.enable_scheduling();
    let result = tokio::select! {
        result = listener.join_next() => result.transpose().map(|_| ()).map_err(Into::into),
        result = super::shutdown_signal() => result.map_err(Into::into),
    };
    drop(listener);
    tokio::join!(server.shutdown_runs(), server.release_temporary_links());
    result
}

async fn open_ssh_engine(root: &Path) -> Result<UnixStream> {
    match connect(root).await {
        Ok(client) => return Ok(client),
        Err(e)
            if matches!(
                e.kind(),
                io::ErrorKind::NotFound | io::ErrorKind::ConnectionRefused
            ) => {}
        Err(e) => return Err(e.into()),
    }
    // An anonymous private log captures startup failures without keeping
    // an SSH pipe open for the lifetime of a detached worker.
    let mut diagnostic = tempfile::tempfile()?;
    let mut command = tokio::process::Command::new(std::env::current_exe()?);
    command
        .arg("--ssh-worker")
        .arg("--base-dir")
        .arg(root)
        .env_remove("G3_TOKEN")
        .env_remove("G3_READ_TOKEN")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(diagnostic.try_clone()?);
    // SAFETY: setsid is async-signal-safe. Do not retain the controlling
    // terminal or any of the SSH session's pipes in the engine.
    unsafe {
        command.pre_exec(|| nix::unistd::setsid().map(|_| ()).map_err(io::Error::from));
    }
    let mut child = command
        .spawn()
        .context("Could not start the detached SSH server")?;
    // Concurrent launches race for server.lock. Even if our child lost,
    // connect to the winner rather than trying to replace its socket.
    let deadline = tokio::time::Instant::now() + Duration::from_secs(30);
    let mut exited = None;
    loop {
        if let Ok(client) = connect(root).await {
            tokio::spawn(async move {
                let _ = child.wait().await;
            });
            return Ok(client);
        }
        if child.try_wait()?.is_some() {
            let at = exited.get_or_insert_with(tokio::time::Instant::now);
            if at.elapsed() >= Duration::from_secs(2) {
                use std::io::{Read, Seek};
                let mut message = String::new();
                diagnostic.rewind()?;
                let _ = diagnostic.take(4096).read_to_string(&mut message);
                let reason = message
                    .lines()
                    .rev()
                    .find(|line| !line.trim().is_empty())
                    .unwrap_or("Check the folder permissions and server lock.");
                anyhow::bail!(
                    "The SSH server could not open its workspace. {}",
                    reason.trim()
                );
            }
        }
        ensure!(
            tokio::time::Instant::now() < deadline,
            "Timed out opening the SSH workspace."
        );
        tokio::time::sleep(Duration::from_millis(75)).await;
    }
}

pub async fn ssh(root: PathBuf) -> Result<()> {
    let mut client = open_ssh_engine(&root).await?;
    ensure!(
        client.peer_cred()?.uid() == owner(),
        "Unexpected desktop owner"
    );
    let (mut read, mut write) = client.split();
    let (mut stdin, mut stdout) = (tokio::io::stdin(), tokio::io::stdout());
    tokio::select! {
        result=tokio::io::copy(&mut stdin,&mut write) => {result?;}
        result=tokio::io::copy(&mut read,&mut stdout) => {result?;}
    }
    use tokio::io::AsyncWriteExt;
    stdout.flush().await?;
    Ok(())
}
