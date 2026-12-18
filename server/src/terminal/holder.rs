//! Each Unix PTY belongs to a detached copy of the host executable. A private
//! socket pair carries startup parameters and doubles as the first connection.
use super::*;
use anyhow::{anyhow, bail};
use nix::libc;
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::{self, Read, Write},
    net::Shutdown,
    os::{
        fd::{AsRawFd, FromRawFd},
        unix::{
            fs::{DirBuilderExt, MetadataExt, PermissionsExt, symlink},
            net::{UnixListener, UnixStream},
            process::CommandExt,
        },
    },
    path::PathBuf,
    process::{Command, Stdio},
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};

pub const PTY_HOLDER_ARG: &str = "--g3-pty-holder";
const TIMEOUT: Duration = Duration::from_secs(5);

#[derive(Serialize, Deserialize)]
struct Metadata {
    thread_id: Id,
    terminal_id: Id,
    cwd: PathBuf,
    stop_on_settle: bool,
    action: Option<Id>,
    pid: u32,
    rows: u16,
    cols: u16,
}

impl Metadata {
    fn save(&self, socket: &Path) -> Result<()> {
        let mut file = tempfile::NamedTempFile::new_in(socket.parent().unwrap())?;
        serde_json::to_writer(&mut file, self)?;
        file.persist(socket.with_extension("json"))?;
        Ok(())
    }
}

// Each frame has two big-endian lengths, a JSON header, and optional raw
// bytes (input, output or scrollback). Never JSON-expand an 8 MiB snapshot.
#[derive(Serialize, Deserialize)]
enum Frame {
    Start {
        meta: Metadata,
        project: Option<PathBuf>,
        command: Option<String>,
    },
    Write,
    Resize {
        rows: u16,
        cols: u16,
    },
    QueryActivity,
    Kill,
    Attached {
        pid: u32,
        base_offset: u64,
        active: Option<String>,
    },
    Output {
        offset: u64,
    },
    Activity(Option<String>),
    Exited(Option<i32>),
    Error(String),
}

fn send(mut socket: &UnixStream, frame: Frame, bytes: &[u8]) -> Result<()> {
    let header = serde_json::to_vec(&frame)?;
    let mut out = io::BufWriter::new(&mut socket);
    out.write_all(&u32::try_from(header.len())?.to_be_bytes())?;
    out.write_all(&u32::try_from(bytes.len())?.to_be_bytes())?;
    out.write_all(&header)?;
    out.write_all(bytes)?;
    out.flush()?;
    Ok(())
}

fn receive(mut socket: &UnixStream) -> Result<(Frame, Vec<u8>)> {
    let mut lens = [0; 8];
    socket.read_exact(&mut lens)?;
    let header = u32::from_be_bytes(lens[..4].try_into()?) as usize;
    let data = u32::from_be_bytes(lens[4..].try_into()?) as usize;
    ensure!(
        header <= 16 << 20 && data <= 16 << 20,
        "Oversized terminal frame"
    );
    let mut header = vec![0; header];
    socket.read_exact(&mut header)?;
    let frame = serde_json::from_slice(&header)?;
    let mut bytes = vec![0; data];
    socket.read_exact(&mut bytes)?;
    Ok((frame, bytes))
}

fn socket_path(directory: &Path, (thread, id): (Id, Id)) -> PathBuf {
    directory.join(format!("{thread}_{id}.sock"))
}

// sockaddr_un.sun_path is just 104 bytes on macOS. Use a short, private
// alias during bind/connect only, without changing the server's working dir.
fn with_socket_path<T>(path: &Path, open: impl FnOnce(&Path) -> io::Result<T>) -> io::Result<T> {
    if path.as_os_str().len() < 104 {
        return open(path);
    }
    let tmp = tempfile::Builder::new()
        .prefix("")
        .permissions(fs::Permissions::from_mode(0o700))
        .tempdir_in("/tmp")?;
    let alias = tmp.path().join("t");
    symlink(path.parent().unwrap(), &alias)?;
    open(&alias.join(path.file_name().unwrap()))
}

fn cleanup(socket: &Path) {
    let _ = fs::remove_file(socket.with_extension("json"));
    let _ = fs::remove_file(socket);
}

pub(super) fn restore(root: &Path, threads: &[Thread], events: Events) -> Result<Terminals> {
    let directory = root.join("terminals");
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(&directory)?;
    let info = directory.symlink_metadata()?;
    ensure!(
        info.is_dir() && info.uid() == nix::unistd::Uid::effective().as_raw(),
        "Unsafe terminal directory"
    );
    fs::set_permissions(&directory, fs::Permissions::from_mode(0o700))?;
    let mut terminals = Terminals {
        directory,
        shells: HashMap::new(),
    };
    // Also check socket-only entries left by a crash between bind and save.
    let mut seen = std::collections::HashSet::new();
    for entry in fs::read_dir(&terminals.directory)? {
        let path = entry?.path();
        if !matches!(
            path.extension().and_then(|ext| ext.to_str()),
            Some("json" | "sock")
        ) {
            continue;
        }
        let socket = path.with_extension("sock");
        if seen.insert(socket.clone())
            && let Err(e) = terminals.reconnect(&socket, threads, events.clone())
        {
            // A shell can exit in the middle of the handshake. Never prevent
            // the rest of the workspace from opening, or unlink a live socket.
            eprintln!("Could not reattach {}: {e:#}", socket.display());
        }
    }
    Ok(terminals)
}

impl Terminals {
    fn reconnect(&mut self, socket: &Path, threads: &[Thread], events: Events) -> Result<()> {
        let stream = match with_socket_path(socket, |p| UnixStream::connect(p)) {
            Ok(stream) => stream,
            Err(e)
                if matches!(
                    e.kind(),
                    io::ErrorKind::ConnectionRefused | io::ErrorKind::NotFound
                ) =>
            {
                cleanup(socket);
                return Ok(());
            }
            Err(e) => return Err(e.into()),
        };
        // Read the snapshot first. A holder still starting up publishes its
        // metadata before serving the first reattachment.
        stream.set_read_timeout(Some(TIMEOUT))?;
        let snapshot = receive(&stream)?;
        let meta: Metadata = serde_json::from_slice(&fs::read(socket.with_extension("json"))?)?;
        let key = (meta.thread_id, meta.terminal_id);
        ensure!(
            socket_path(&self.directory, key) == socket
                && matches!(snapshot.0, Frame::Attached { pid, .. } if pid == meta.pid),
            "Terminal metadata does not match holder"
        );
        if !threads.iter().any(|thread| thread.id == key.0) {
            send(&stream, Frame::Kill, &[])?;
            return Ok(());
        }
        let shell = Shell::attach(stream, snapshot, key, meta.stop_on_settle, None, events)?;
        self.shells.insert(key, shell);
        Ok(())
    }

    pub(super) fn spawn(
        &self,
        key: (Id, Id),
        (cwd, project): (&Path, Option<&Path>),
        size: PtySize,
        stop_on_settle: bool,
        launch: Option<Launch<'_>>,
        events: Events,
    ) -> Result<Shell> {
        let socket = socket_path(&self.directory, key);
        let (server, holder) = UnixStream::pair()?;
        let fd = holder.as_raw_fd();
        let mut cmd = Command::new(std::env::current_exe()?);
        cmd.arg(PTY_HOLDER_ARG)
            .arg(&socket)
            .arg(fd.to_string())
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .env_remove("G3_TOKEN")
            .env_remove("G3_READ_TOKEN");
        // SAFETY: Only async-signal-safe calls between fork and exec. Clear
        // CLOEXEC on the holder end in the child only.
        unsafe {
            cmd.pre_exec(move || {
                if libc::setsid() == -1
                    || libc::fcntl(fd, libc::F_SETFD, 0) == -1
                    || libc::signal(libc::SIGHUP, libc::SIG_IGN) == libc::SIG_ERR
                    || libc::signal(libc::SIGPIPE, libc::SIG_IGN) == libc::SIG_ERR
                {
                    return Err(io::Error::last_os_error());
                }
                Ok(())
            });
        }
        let mut process = cmd.spawn()?;
        drop(holder);
        thread::spawn(move || {
            let _ = process.wait();
        });
        let meta = Metadata {
            thread_id: key.0,
            terminal_id: key.1,
            cwd: cwd.into(),
            stop_on_settle,
            action: launch.as_ref().map(|run| run.action),
            pid: 0,
            rows: size.rows,
            cols: size.cols,
        };
        server.set_write_timeout(Some(TIMEOUT))?;
        let start = Frame::Start {
            meta,
            project: project.map(Path::to_owned),
            command: launch.as_ref().map(|run| run.command.to_owned()),
        };
        send(&server, start, &[])?;
        server.set_read_timeout(Some(TIMEOUT))?;
        let snapshot = receive(&server)?;
        Shell::attach(server, snapshot, key, stop_on_settle, launch, events)
    }
}

pub(super) fn query_activity_socket(socket: &UnixStream) {
    let _ = socket.set_write_timeout(Some(Duration::from_millis(250)));
    let _ = send(socket, Frame::QueryActivity, &[]);
}

impl Shell {
    fn attach(
        socket: UnixStream,
        (frame, scrollback): (Frame, Vec<u8>),
        (thread, id): (Id, Id),
        stop_on_settle: bool,
        launch: Option<Launch<'_>>,
        (events, output): Events,
    ) -> Result<Self> {
        socket.set_write_timeout(Some(TIMEOUT))?;
        let (pid, base_offset, active) = match frame {
            Frame::Attached {
                pid,
                base_offset,
                active,
            } => (pid, base_offset, active),
            Frame::Error(message) => bail!("{message}"),
            _ => bail!("Expected terminal snapshot"),
        };
        socket.set_read_timeout(None)?;
        let mut log = Log {
            end: base_offset,
            ..Default::default()
        };
        log.push(&scrollback);
        let state = Arc::new(Mutex::new(State {
            log,
            active,
            closed: false,
        }));
        let shell = Shell {
            socket: socket.try_clone()?,
            stop_on_settle,
            state: state.clone(),
        };
        let done = launch.and_then(|run| run.started(thread, id, &events));
        thread::spawn(move || {
            let mut result = Err(anyhow!("Lost connection to terminal process {pid}"));
            while let Ok((frame, bytes)) = receive(&socket) {
                match frame {
                    Frame::Output { offset } => {
                        let mut state = state.lock().unwrap();
                        if state.log.end != offset {
                            break;
                        }
                        state.log.push(&bytes);
                        drop(state);
                        let _ = output.send(Event::Terminal(thread, id, offset, bytes));
                    }
                    Frame::Activity(name) => {
                        let mut state = state.lock().unwrap();
                        if state.active != name {
                            state.active = name.clone();
                            let _ = events.send(Event::TerminalActivity(thread, id, name));
                        }
                    }
                    Frame::Exited(code) => {
                        result = match code {
                            Some(0) => Ok(()),
                            Some(code) => Err(anyhow!("exited with status {code}")),
                            None => Err(anyhow!("terminal was terminated")),
                        };
                        break;
                    }
                    Frame::Error(message) => {
                        let _ = events.send(Event::Error(message));
                    }
                    _ => break,
                }
            }
            if let Some(done) = done {
                let _ = done.send(result);
            }
            state.lock().unwrap().closed = true;
            let _ = events.send(Event::Closed(thread, id));
        });
        Ok(shell)
    }

    pub(super) fn write(&self, bytes: Vec<u8>) -> Result<()> {
        send(&self.socket, Frame::Write, &bytes)
    }
    pub(super) fn resize(&self, size: PtySize) -> Result<()> {
        send(
            &self.socket,
            Frame::Resize {
                rows: size.rows,
                cols: size.cols,
            },
            &[],
        )
    }
    pub(super) fn kill(self) {
        let _ = send(&self.socket, Frame::Kill, &[]);
    }
}

impl Drop for Shell {
    fn drop(&mut self) {
        // The output reader holds another reference. Half-close so the holder
        // sees a detach while still allowing a final Exited after a Kill.
        let _ = self.socket.shutdown(Shutdown::Write);
    }
}

pub fn run_pty_holder() -> Result<()> {
    let mut args = std::env::args_os().skip(2);
    let path = PathBuf::from(args.next().context("Missing terminal socket")?);
    let fd: i32 = args
        .next()
        .context("Missing startup socket")?
        .to_string_lossy()
        .parse()?;
    ensure!(fd > 2 && path.is_absolute(), "Invalid holder arguments");
    // SAFETY: The parent transferred ownership across exec. Verify the fd
    // before taking ownership and prevent it from escaping to the shell.
    let socket = unsafe {
        ensure!(
            libc::fcntl(fd, libc::F_SETFD, libc::FD_CLOEXEC) != -1,
            "Invalid startup socket"
        );
        UnixStream::from_raw_fd(fd)
    };
    socket.set_write_timeout(Some(TIMEOUT))?;
    let start = || -> Result<_> {
        let (
            Frame::Start {
                mut meta,
                project,
                command,
            },
            _,
        ) = receive(&socket)?
        else {
            bail!("Missing terminal parameters");
        };
        ensure!(
            socket_path(
                path.parent().context("Missing socket directory")?,
                (meta.thread_id, meta.terminal_id)
            ) == path,
            "Invalid socket path"
        );
        let listener = with_socket_path(&path, |p| UnixListener::bind(p))?;
        let files = Files(path.clone());
        fs::set_permissions(&path, fs::Permissions::from_mode(0o600))?;
        let (mut pty, reader) = pty::Pty::spawn(
            &meta.cwd,
            project.as_deref(),
            size(meta.rows, meta.cols),
            command.as_deref(),
        )?;
        meta.pid = pty.child.process_id().context("Missing shell PID")?;
        if let Err(e) = meta.save(&path) {
            pty.kill(meta.stop_on_settle);
            let _ = pty.child.wait();
            return Err(e);
        }
        Ok((files, listener, meta, pty, reader))
    };
    let (files, listener, meta, pty, reader) = match start() {
        Ok(started) => started,
        Err(e) => {
            let _ = send(&socket, Frame::Error(format!("{e:#}")), &[]);
            return Err(e);
        }
    };
    serve(files, listener, socket, meta, pty, reader)
}

struct Files(PathBuf);
impl Drop for Files {
    fn drop(&mut self) {
        cleanup(&self.0);
    }
}

enum Message {
    Connect(UnixStream),
    Command(u64, Frame, Vec<u8>),
    Disconnect(u64),
    Output(Vec<u8>),
    Eof,
}

// Serialize snapshots and output in one loop. A generation prevents a late
// disconnect or command from a superseded connection affecting the new one.
#[derive(Default)]
struct Peer {
    socket: Option<UnixStream>,
    generation: u64,
}

impl Peer {
    fn disconnect(&mut self) {
        if let Some(socket) = self.socket.take() {
            let _ = socket.shutdown(Shutdown::Both);
        }
    }
    fn send(&mut self, frame: Frame, bytes: &[u8]) {
        if let Some(socket) = &self.socket
            && send(socket, frame, bytes).is_err()
        {
            self.disconnect();
        }
    }
    fn connect(
        &mut self,
        socket: UnixStream,
        tx: mpsc::SyncSender<Message>,
        pid: u32,
        active: Option<String>,
        log: &mut Log,
    ) {
        self.disconnect();
        self.generation += 1;
        let generation = self.generation;
        let Ok(reader) = socket.try_clone() else {
            return;
        };
        if socket.set_write_timeout(Some(TIMEOUT)).is_err() {
            return;
        }
        self.socket = Some(socket);
        let base_offset = log.end - log.data.len() as u64;
        self.send(
            Frame::Attached {
                pid,
                base_offset,
                active,
            },
            log.data.make_contiguous(),
        );
        thread::spawn(move || {
            while let Ok((frame, bytes)) = receive(&reader) {
                if tx.send(Message::Command(generation, frame, bytes)).is_err() {
                    return;
                }
            }
            let _ = tx.send(Message::Disconnect(generation));
        });
    }
}

fn serve(
    files: Files,
    listener: UnixListener,
    socket: UnixStream,
    mut meta: Metadata,
    mut pty: pty::Pty,
    mut reader: Box<dyn Read + Send>,
) -> Result<()> {
    let (tx, rx) = mpsc::sync_channel(128);
    let mut peer = Peer::default();
    let mut log = Log::default();
    peer.connect(socket, tx.clone(), meta.pid, pty.subprocess(), &mut log);
    let accept = tx.clone();
    thread::spawn(move || {
        loop {
            match listener.accept() {
                Ok((socket, _)) => {
                    if accept.send(Message::Connect(socket)).is_err() {
                        break;
                    }
                }
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(_) => thread::sleep(Duration::from_millis(100)),
            }
        }
    });
    let output = tx.clone();
    thread::spawn(move || {
        let mut buf = [0; 16384];
        loop {
            match reader.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => {
                    if output.send(Message::Output(buf[..n].to_vec())).is_err() {
                        return;
                    }
                }
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(_) => break,
            }
        }
        let _ = output.send(Message::Eof);
    });

    // EOF normally follows shell exit. Also check the child independently:
    // a background job may retain a slave descriptor indefinitely.
    let mut check = Instant::now() + Duration::from_secs(1);
    let mut eof = false;
    let status = loop {
        if Instant::now() >= check {
            if let Some(exit) = pty.child.try_wait()? {
                break exit;
            }
            check = Instant::now() + Duration::from_secs(1);
        }
        let Ok(message) = rx.recv_timeout(check.saturating_duration_since(Instant::now())) else {
            continue;
        };
        match message {
            Message::Output(bytes) => {
                let offset = log.push(&bytes);
                peer.send(Frame::Output { offset }, &bytes);
            }
            Message::Eof => {
                eof = true;
                check = Instant::now();
            }
            Message::Connect(socket) => {
                peer.connect(socket, tx.clone(), meta.pid, pty.subprocess(), &mut log)
            }
            Message::Disconnect(g) if g == peer.generation => peer.disconnect(),
            Message::Command(g, frame, bytes) if g == peer.generation => match frame {
                Frame::Write => {
                    if pty.writer.try_send(bytes).is_err() {
                        peer.send(
                            Frame::Error("Terminal input buffer unavailable".into()),
                            &[],
                        );
                    }
                }
                Frame::Resize { rows, cols } => {
                    let size = size(rows, cols);
                    if let Err(e) = pty.master.resize(size) {
                        peer.send(Frame::Error(e.to_string()), &[]);
                    } else {
                        (meta.rows, meta.cols) = (size.rows, size.cols);
                        if let Err(e) = meta.save(&files.0) {
                            peer.send(Frame::Error(e.to_string()), &[]);
                        }
                    }
                }
                Frame::QueryActivity => peer.send(Frame::Activity(pty.subprocess()), &[]),
                Frame::Kill => {
                    pty.kill(meta.stop_on_settle);
                    break pty.child.wait()?;
                }
                _ => peer.disconnect(),
            },
            _ => {}
        }
    };
    drop(files);
    // Flush the last PTY bytes before reporting completion for short actions.
    let deadline = Instant::now() + Duration::from_millis(200);
    while !eof && Instant::now() < deadline {
        match rx.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
            Ok(Message::Output(bytes)) => {
                let offset = log.push(&bytes);
                peer.send(Frame::Output { offset }, &bytes);
            }
            Ok(Message::Eof) | Err(_) => break,
            _ => {}
        }
    }
    peer.send(Frame::Exited(Some(status.exit_code() as i32)), &[]);
    Ok(())
}
