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
    let Some(url) = path
        .and_then(Path::to_str)
        .filter(|url| prompt_links::recognizes(url) && url.len() <= prompt_links::MAX_URL_BYTES)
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
    if let Some(id) = composer::thread::link_id(url) {
        socket.write_all(id.as_bytes()).await?;
    } else {
        socket.write_all(url.as_bytes()).await?;
    }
    socket.shutdown().await?;
    Ok(true)
}

pub(super) fn listen(base: &Path, tx: async_channel::Sender<String>) -> std::io::Result<()> {
    let socket = UnixListener::bind_addr(&address(base)?)?;
    socket.set_nonblocking(true)?;
    let listener = tokio::net::UnixListener::from_std(socket)?;
    tokio::spawn(async move {
        while let Ok((stream, _)) = listener.accept().await {
            if stream.peer_cred().is_ok_and(|peer| peer.uid() == owner()) {
                // Keep accepting the 16-byte UUID written by older launchers.
                let mut bytes = Vec::new();
                let max = prompt_links::MAX_URL_BYTES;
                if let Ok(Ok(n)) = tokio::time::timeout(
                    std::time::Duration::from_secs(1),
                    stream.take(max as u64 + 1).read_to_end(&mut bytes),
                )
                .await
                    && n <= max
                {
                    let url = if let Ok(raw) = std::str::from_utf8(&bytes)
                        && prompt_links::recognizes(raw)
                    {
                        raw.to_owned()
                    } else if let Ok(id) = Id::from_slice(&bytes) {
                        composer::thread::url(id)
                    } else {
                        continue;
                    };
                    let _ = tx.try_send(url);
                }
            }
        }
    });
    Ok(())
}
