use crate::protocol::*;
use anyhow::{Context, Result, ensure};
use portable_pty::{ChildKiller, CommandBuilder, MasterPty, PtySize, native_pty_system};
use std::{
    collections::{HashMap, VecDeque},
    io::{Read, Write},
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

struct Shell {
    pid: Option<u32>,
    action: bool,
    active: Option<String>,
    stop_on_settle: bool,
    log: Arc<Mutex<Log>>,
    master: Box<dyn MasterPty + Send>,
    writer: std::sync::mpsc::SyncSender<Vec<u8>>,
    child: Box<dyn ChildKiller + Send + Sync>,
}
impl Shell {
    fn subprocess(&self) -> Option<String> {
        let pid = self.pid?;
        // Interactive shells transfer the foreground process group to the job.
        // Expose just the program name, never command arguments or environment.
        #[cfg(unix)]
        if let Some(fg) = self
            .master
            .process_group_leader()
            .filter(|fg| *fg > 1 && *fg as u32 != pid)
        {
            return Some(process_name(fg as u32));
        }
        #[cfg(target_os = "linux")]
        if let Ok(children) = std::fs::read_to_string(format!("/proc/{pid}/task/{pid}/children"))
            && let Some(child) = children
                .split_whitespace()
                .next()
                .and_then(|s| s.parse().ok())
        {
            return Some(process_name(child));
        }
        self.action.then(String::new)
    }
}

#[cfg(unix)]
fn process_name(pid: u32) -> String {
    #[cfg(target_os = "linux")]
    let name = std::fs::read_to_string(format!("/proc/{pid}/comm")).unwrap_or_default();
    #[cfg(target_os = "macos")]
    let name = {
        let mut buf = [0u8; 256];
        // SAFETY: proc_name writes at most the supplied number of bytes into buf.
        let n =
            unsafe { nix::libc::proc_name(pid as i32, buf.as_mut_ptr().cast(), buf.len() as u32) };
        String::from_utf8_lossy(&buf[..(n.max(0) as usize).min(buf.len())]).into_owned()
    };
    #[cfg(not(any(target_os = "linux", target_os = "macos")))]
    let name = String::new();
    name.chars()
        .filter(|ch| !ch.is_control())
        .take(64)
        .collect()
}

impl Drop for Shell {
    fn drop(&mut self) {
        #[cfg(unix)]
        if self.stop_on_settle
            && let Some(group) = self.master.process_group_leader().filter(|pid| *pid > 1)
        {
            // The PTY starts a new session. Its foreground process can be
            // a build or dev server launched by the shell.
            use nix::{
                sys::signal::{Signal, killpg},
                unistd::Pid,
            };
            let _ = killpg(Pid::from_raw(group), Signal::SIGTERM);
        }
        let _ = self.child.kill();
    }
}

#[derive(Default)]
pub struct Terminals(HashMap<(Id, Id), Shell>);

fn size(rows: u16, cols: u16) -> PtySize {
    PtySize {
        rows: rows.clamp(2, 500),
        cols: cols.clamp(2, 1000),
        pixel_width: 0,
        pixel_height: 0,
    }
}
impl Terminals {
    pub fn update_activity(&mut self, events: &broadcast::Sender<Event>) {
        for (&(thread, id), shell) in &mut self.0 {
            let active = shell.subprocess();
            if shell.active != active {
                shell.active = active.clone();
                let _ = events.send(Event::TerminalActivity(thread, id, active));
            }
        }
    }
    pub fn active(&self, thread: Id) -> Vec<(Id, String)> {
        self.0
            .iter()
            .filter(|((owner, _), _)| *owner == thread)
            .filter_map(|(&(_, id), shell)| shell.active.clone().map(|name| (id, name)))
            .collect()
    }

    pub fn list(&self, thread: Id) -> Vec<Id> {
        self.0
            .keys()
            .filter(|(t, _)| *t == thread)
            .map(|(_, id)| *id)
            .collect()
    }
    pub fn scrollback(&self, thread: Id, id: Id) -> Result<Event> {
        let log = self
            .0
            .get(&(thread, id))
            .context("Terminal closed")?
            .log
            .lock()
            .unwrap();
        Ok(Event::Terminal(
            thread,
            id,
            log.end - log.data.len() as u64,
            log.data.iter().copied().collect(),
        ))
    }
    pub fn blocks_settle(&self, thread: Id) -> bool {
        self.0
            .iter()
            .any(|((owner, _), shell)| *owner == thread && !shell.stop_on_settle)
    }
    pub fn close(&mut self, thread: Id, id: Id) {
        self.0.remove(&(thread, id));
    }
    pub fn close_thread(&mut self, thread: Id) {
        self.0.retain(|(t, _), _| *t != thread);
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
        (cwd, project): (&Path, Option<&Path>),
        size: PtySize,
        stop_on_settle: bool,
        launch: Option<Launch<'_>>,
        (events, output): Events,
    ) -> Result<()> {
        let (thread, id) = key;
        ensure!(!self.0.contains_key(&key), "Terminal already exists");
        let pair = native_pty_system().openpty(size)?;
        let mut cmd = CommandBuilder::new(
            std::env::var("G3CODE_TERMINAL_SHELL")
                .or_else(|_| std::env::var("G3_TERMINAL_SHELL"))
                .or_else(|_| std::env::var("T3CODE_TERMINAL_SHELL"))
                .or_else(|_| std::env::var("SHELL"))
                .unwrap_or_else(|_| "/bin/sh".into()),
        );
        for (root_key, worktree_key) in [
            ("G3CODE_PROJECT_ROOT", "G3CODE_WORKTREE_PATH"),
            ("T3CODE_PROJECT_ROOT", "T3CODE_WORKTREE_PATH"),
        ] {
            cmd.env_remove(root_key);
            cmd.env_remove(worktree_key);
            if let Some(root) = project {
                cmd.env(root_key, root);
                if root != cwd {
                    cmd.env(worktree_key, cwd);
                }
            }
        }
        if let Some(run) = &launch {
            cmd.arg("-c");
            cmd.arg(run.command);
        }
        cmd.cwd(cwd);
        cmd.env("TERM", "xterm-256color");
        cmd.env("COLORTERM", "truecolor");
        cmd.env("TERM_PROGRAM", "g3code");
        cmd.env_remove("G3_TOKEN");
        cmd.env_remove("G3_READ_TOKEN");
        let mut reader = pair.master.try_clone_reader()?;
        let mut stream = pair.master.take_writer()?;
        let (writer, bytes) = std::sync::mpsc::sync_channel::<Vec<u8>>(128);
        std::thread::spawn(move || {
            while let Ok(data) = bytes.recv() {
                if stream.write_all(&data).is_err() {
                    break;
                }
            }
        });
        let mut child = pair.slave.spawn_command(cmd)?;
        let killer = child.clone_killer();
        let log = Arc::new(Mutex::new(Log::default()));
        self.0.insert(
            key,
            Shell {
                pid: child.process_id(),
                active: None,
                action: launch.is_some(),
                stop_on_settle,
                log: log.clone(),
                master: pair.master,
                writer,
                child: killer,
            },
        );
        let done = launch.and_then(|run| {
            let _ = events.send(Event::ActionStarted {
                thread,
                terminal: id,
                action: run.action,
            });
            run.finished
        });
        std::thread::spawn(move || {
            let mut bytes = [0; 16384];
            while let Ok(n) = reader.read(&mut bytes) {
                if n == 0 {
                    break;
                }
                let start = log.lock().unwrap().push(&bytes[..n]);
                let _ = output.send(Event::Terminal(thread, id, start, bytes[..n].to_vec()));
            }
            let status = child.wait();
            if let Some(done) = done {
                let result = status.map_err(anyhow::Error::from).and_then(|exit| {
                    ensure!(exit.success(), "exited with status {}", exit.exit_code());
                    Ok(())
                });
                let _ = done.send(result);
            }
            let _ = events.send(Event::Closed(thread, id));
        });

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
                .0
                .get_mut(&key)
                .context("Terminal closed")?
                .writer
                .try_send(bytes)
                .map_err(|_| anyhow::anyhow!("Terminal input buffer unavailable"))?,
            TerminalAction::Resize { rows, cols } => self
                .0
                .get(&key)
                .context("Terminal closed")?
                .master
                .resize(size(rows, cols))?,
            TerminalAction::Close => {
                self.0.remove(&key);
            }
        }
        Ok(())
    }
}
