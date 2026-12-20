use crate::protocol::*;
use anyhow::{Context, Result, ensure};
use portable_pty::PtySize;
use std::{
    collections::{HashMap, VecDeque},
    path::Path,
    sync::{Arc, Mutex},
};
use tokio::sync::broadcast;

#[derive(Default)]
struct Log {
    data: VecDeque<u8>,
    end: u64,
    lines: usize,
}
impl Log {
    fn push(&mut self, bytes: &[u8]) -> u64 {
        let start = self.end;
        self.end += bytes.len() as u64;
        self.data.extend(bytes);
        self.lines += bytes.iter().filter(|&&b| b == b'\n').count();
        while self.lines > 5000 || self.data.len() > 8 * 1024 * 1024 {
            if self.data.pop_front() == Some(b'\n') {
                self.lines -= 1;
            }
        }
        start
    }
}
type Events = (broadcast::Sender<Event>, broadcast::Sender<Event>);

pub(super) struct Launch<'a> {
    pub command: &'a str,
    pub action: Id,
    pub project: &'a Path,
    pub stop_on_settle: bool,
    pub finished: Option<std::sync::mpsc::Sender<Result<()>>>,
}

impl Launch<'_> {
    fn started(
        self,
        thread: Id,
        terminal: Id,
        events: &broadcast::Sender<Event>,
    ) -> Option<std::sync::mpsc::Sender<Result<()>>> {
        let _ = events.send(Event::ActionStarted {
            thread,
            terminal,
            action: self.action,
        });
        self.finished
    }
}

#[cfg(unix)]
mod holder;
#[cfg(unix)]
pub use holder::{PTY_HOLDER_ARG, run_pty_holder};
mod pty;

#[derive(Default)]
struct State {
    log: Log,
    active: Option<String>,
    closed: bool,
}

struct Shell {
    state: Arc<Mutex<State>>,
    stop_on_settle: bool,
    #[cfg(unix)]
    socket: std::os::unix::net::UnixStream,
    #[cfg(not(unix))]
    local: local::Local,
}

#[cfg(not(unix))]
mod local;

pub struct Terminals {
    shells: HashMap<(Id, Id), Shell>,
    #[cfg(unix)]
    directory: std::path::PathBuf,
}

fn size(rows: u16, cols: u16) -> PtySize {
    PtySize {
        rows: rows.clamp(2, 500),
        cols: cols.clamp(2, 1000),
        pixel_width: 0,
        pixel_height: 0,
    }
}
impl Terminals {
    pub fn restore(root: &Path, threads: &[Thread], events: Events) -> Result<Self> {
        #[cfg(unix)]
        return holder::restore(root, threads, events);
        #[cfg(not(unix))]
        {
            let _ = (root, threads, events);
            Ok(Self {
                shells: HashMap::new(),
            })
        }
    }

    #[cfg(unix)]
    pub fn activity_handles(&self) -> Vec<std::os::unix::net::UnixStream> {
        self.shells
            .values()
            .filter_map(|shell| shell.socket.try_clone().ok())
            .collect()
    }

    #[cfg(unix)]
    pub fn query_activity_handles(sockets: Vec<std::os::unix::net::UnixStream>) {
        for socket in sockets {
            holder::query_activity_socket(&socket);
        }
    }

    #[cfg(not(unix))]
    pub fn activity_handles(&self) -> Vec<()> {
        for shell in self.shells.values() {
            shell.query_activity();
        }
        Vec::new()
    }

    #[cfg(not(unix))]
    pub fn query_activity_handles(_: Vec<()>) {}
    pub fn active(&self, thread: Id) -> Vec<(Id, String)> {
        self.shells
            .iter()
            .filter(|((owner, _), _)| *owner == thread)
            .filter_map(|(&(_, id), shell)| {
                shell
                    .state
                    .lock()
                    .unwrap()
                    .active
                    .clone()
                    .map(|name| (id, name))
            })
            .collect()
    }

    pub fn list(&self, thread: Id) -> Vec<Id> {
        let mut ids: Vec<Id> = self
            .shells
            .keys()
            .filter(|(t, _)| *t == thread)
            .map(|(_, id)| *id)
            .collect();
        #[cfg(unix)]
        ids.sort_by_cached_key(|id| {
            let created =
                std::fs::symlink_metadata(self.directory.join(format!("{thread}_{id}.sock")))
                    .ok()
                    .and_then(|meta| meta.created().ok().or_else(|| meta.modified().ok()));
            (created.is_none(), created, *id)
        });
        #[cfg(not(unix))]
        ids.sort_unstable();
        ids
    }
    pub fn scrollback(&self, thread: Id, id: Id) -> Result<Event> {
        let state = self
            .shells
            .get(&(thread, id))
            .context("Terminal closed")?
            .state
            .lock()
            .unwrap();
        let log = &state.log;
        Ok(Event::Terminal(
            thread,
            id,
            log.end - log.data.len() as u64,
            log.data.iter().copied().collect(),
        ))
    }
    pub fn blocks_settle(&self, thread: Id) -> bool {
        self.shells
            .iter()
            .any(|((owner, _), shell)| *owner == thread && !shell.stop_on_settle)
    }
    // A late Closed event from an old connection must never kill a new PTY.
    pub fn reap(&mut self, thread: Id, id: Id) {
        if self
            .shells
            .get(&(thread, id))
            .is_some_and(|s| s.state.lock().unwrap().closed)
        {
            self.shells.remove(&(thread, id));
        }
    }
    pub fn reap_closed(&mut self) {
        self.shells.retain(|_, s| !s.state.lock().unwrap().closed);
    }
    pub fn close(&mut self, thread: Id, id: Id) {
        if let Some(shell) = self.shells.remove(&(thread, id)) {
            shell.kill();
        }
    }
    pub fn close_thread(&mut self, thread: Id) {
        for id in self.list(thread) {
            self.close(thread, id);
        }
    }
    pub(super) fn run_action(
        &mut self,
        thread: Id,
        id: Id,
        cwd: &Path,
        launch: Launch<'_>,
        tx: Events,
    ) -> Result<()> {
        self.open(
            (thread, id),
            (cwd, Some(launch.project)),
            size(13, 80),
            launch.stop_on_settle,
            Some(launch),
            tx,
        )
    }
    fn open(
        &mut self,
        key: (Id, Id),
        location: (&Path, Option<&Path>),
        size: PtySize,
        stop_on_settle: bool,
        launch: Option<Launch<'_>>,
        events: Events,
    ) -> Result<()> {
        ensure!(!self.shells.contains_key(&key), "Terminal already exists");
        let shell = self.spawn(key, location, size, stop_on_settle, launch, events)?;
        self.shells.insert(key, shell);
        Ok(())
    }
    pub fn handle(
        &mut self,
        thread: Id,
        id: Id,
        location: (&Path, Option<&Path>),
        action: TerminalAction,
        (events, output): (broadcast::Sender<Event>, broadcast::Sender<Event>),
    ) -> Result<()> {
        let key = (thread, id);
        match action {
            TerminalAction::Open {
                rows,
                cols,
                stop_on_settle,
            } => {
                self.open(
                    key,
                    location,
                    size(rows, cols),
                    stop_on_settle,
                    None,
                    (events, output),
                )?;
            }
            TerminalAction::Write(bytes) => self
                .shells
                .get(&key)
                .context("Terminal closed")?
                .write(bytes)?,
            TerminalAction::Resize { rows, cols } => self
                .shells
                .get(&key)
                .context("Terminal closed")?
                .resize(size(rows, cols))?,
            TerminalAction::Close => self.close(thread, id),
        }
        Ok(())
    }
}
