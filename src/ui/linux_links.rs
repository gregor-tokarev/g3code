//! XDG launches Exec with a URL even when a window is already running.
//! Use an abstract socket per local profile, so a crash leaves no socket file.
use super::*;
use g3_server::transport::local::owner;
use std::{
    os::{
        linux::net::SocketAddrExt,
        unix::net::{SocketAddr, UnixListener, UnixStream},
    },
    path::Path,
};
use tokio::io::AsyncReadExt;

fn address(base: &Path) -> std::io::Result<SocketAddr> {
    use sha2::{Digest, Sha256};
    let base = base.canonicalize().unwrap_or_else(|_| base.to_owned());
    let key = Sha256::digest(base.as_os_str().as_encoded_bytes());
    SocketAddr::from_abstract_name(format!("g3code-{}-{key:x}", owner()))
}

pub(crate) async fn forward(base: &Path, path: Option<&Path>) -> anyhow::Result<bool> {
    use tokio::io::AsyncWriteExt;
    let Some(id) = path
        .and_then(Path::to_str)
        .and_then(composer::thread::link_id)
    else {
        return Ok(false);
    };
    let Ok(socket) = UnixStream::connect_addr(&address(base)?) else {
        return Ok(false);
    };
    socket.set_nonblocking(true)?;
    let mut socket = tokio::net::UnixStream::from_std(socket)?;
    anyhow::ensure!(
        socket.peer_cred()?.uid() == owner(),
        "Unexpected desktop owner."
    );
    socket.write_all(id.as_bytes()).await?;
    Ok(true)
}

pub(super) fn listen(base: &Path, tx: async_channel::Sender<Id>) -> std::io::Result<()> {
    let socket = UnixListener::bind_addr(&address(base)?)?;
    socket.set_nonblocking(true)?;
    let listener = tokio::net::UnixListener::from_std(socket)?;
    tokio::spawn(async move {
        while let Ok((mut stream, _)) = listener.accept().await {
            if stream.peer_cred().is_ok_and(|peer| peer.uid() == owner()) {
                let mut bytes = [0; 16];
                if let Ok(Ok(_)) = tokio::time::timeout(
                    std::time::Duration::from_secs(1),
                    stream.read_exact(&mut bytes),
                )
                .await
                {
                    let _ = tx.try_send(Id::from_bytes(bytes));
                }
            }
        }
    });
    Ok(())
}
