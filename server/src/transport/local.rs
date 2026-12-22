//! Local transport for an authenticated SSH session. No TCP port, browser or
//! shared login secret is involved. Only the workspace owner can reuse it.
use super::{
    Command, Connection, Reply, Server,
    pairing::{DesktopAccess, LocalInvites},
};
use anyhow::{Result, ensure};
use futures_util::{SinkExt, StreamExt};
use std::sync::{Arc, Mutex};
use std::{
    io,
    os::unix::fs::{MetadataExt, PermissionsExt, symlink},
    path::{Path, PathBuf},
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
                if let Some(invites)=&invites && let crate::Request::Link(crate::LinkRequest::Access(action))=cmd.request {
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
        loop {
            tokio::select! {
                Ok((io,_)) = listener.accept() => {
                    if io.peer_cred().is_ok_and(|peer| peer.uid() == owner()) {
                        sessions.spawn(session(server.clone(), io,Some(invites.clone())));
                    }
                }
                Some(_) = sessions.join_next() => {}
                else => break
            }
        }
    });
    Ok(tasks)
}

pub async fn ssh(root: std::path::PathBuf) -> Result<()> {
    let mut stdio = tokio::io::join(tokio::io::stdin(), tokio::io::stdout());
    if let Ok(mut client) = connect(&root).await {
        ensure!(
            client.peer_cred()?.uid() == owner(),
            "Unexpected desktop owner"
        );
        let (mut read, mut write) = tokio::io::split(&mut client);
        let (mut stdin, mut stdout) = tokio::io::split(&mut stdio);
        tokio::select! {
            result=tokio::io::copy(&mut stdin,&mut write) => {result?;}
            result=tokio::io::copy(&mut read,&mut stdout) => {result?;}
        }
        return Ok(());
    }
    let server = Server::open(root.clone())?;
    server.enable_scheduling();
    let _listener = listen(server.clone(), &root)?;
    session(server, stdio, None).await
}
