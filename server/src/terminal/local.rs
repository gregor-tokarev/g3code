// Platforms without Unix sockets retain the in-process PTY backend.
use super::*;
use portable_pty::{ChildKiller, MasterPty};
use std::io::Read;

pub(super) struct Local {
    master: Box<dyn MasterPty + Send>,
    writer: std::sync::mpsc::SyncSender<Vec<u8>>,
    child: Box<dyn ChildKiller + Send + Sync>,
}

impl Drop for Local {
    fn drop(&mut self) {
        let _ = self.child.kill();
    }
}

impl Shell {
    pub(super) fn kill(self) {}
    pub(super) fn query_activity(&self) {}
    pub(super) fn write(&self, bytes: Vec<u8>) -> Result<()> {
        self.local
            .writer
            .try_send(bytes)
            .map_err(|_| anyhow::anyhow!("Terminal input buffer unavailable"))
    }
    pub(super) fn resize(&self, size: PtySize) -> Result<()> {
        self.local.master.resize(size)
    }
}

impl Terminals {
    pub(super) fn spawn(
        &self,
        (thread, id): (Id, Id),
        (cwd, project): (&Path, Option<&Path>),
        size: PtySize,
        stop_on_settle: bool,
        launch: Option<Launch<'_>>,
        (events, output): Events,
    ) -> Result<Shell> {
        let (pty, mut reader) = pty::Pty::spawn(
            thread,
            cwd,
            project,
            size,
            launch.as_ref().map(|run| run.command),
        )?;
        let state = Arc::new(Mutex::new(State {
            active: launch.as_ref().map(|_| String::new()),
            ..Default::default()
        }));
        let mut child = pty.child;
        let shell = Shell {
            state: state.clone(),
            stop_on_settle,
            local: Local {
                master: pty.master,
                writer: pty.writer,
                child: child.clone_killer(),
            },
        };
        let done = launch.and_then(|run| run.started(thread, id, &events));
        std::thread::spawn(move || {
            let mut bytes = [0; 16384];
            while let Ok(n) = reader.read(&mut bytes) {
                if n == 0 {
                    break;
                }
                let start = state.lock().unwrap().log.push(&bytes[..n]);
                let _ = output.send(Event::Terminal(thread, id, start, bytes[..n].to_vec()));
            }
            let status = child.wait();
            if let Some(done) = done {
                let _ = done.send(status.map_err(anyhow::Error::from).and_then(|exit| {
                    ensure!(exit.success(), "exited with status {}", exit.exit_code());
                    Ok(())
                }));
            }
            state.lock().unwrap().closed = true;
            let _ = events.send(Event::Closed(thread, id));
        });
        Ok(shell)
    }
}
