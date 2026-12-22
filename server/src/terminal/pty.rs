use super::*;
use portable_pty::{Child, CommandBuilder, MasterPty, native_pty_system};
use std::io::{Read, Write};
use std::path::PathBuf;

pub(super) struct Pty {
    pub master: Box<dyn MasterPty + Send>,
    pub writer: std::sync::mpsc::SyncSender<Vec<u8>>,
    pub child: Box<dyn Child + Send + Sync>,
    #[cfg(unix)]
    action: bool,
}

// Terminal shell overrides name one executable. Keep paths with spaces
// intact and fall back when an old override no longer exists.
fn shell_path() -> PathBuf {
    [
        "G3CODE_TERMINAL_SHELL",
        "G3_TERMINAL_SHELL",
        "T3CODE_TERMINAL_SHELL",
        "SHELL",
    ]
    .into_iter()
    .filter_map(|key| std::env::var(key).ok())
    .chain(["/bin/zsh", "/bin/bash", "/bin/sh"].map(String::from))
    .find_map(|name| which::which(name.trim()).ok())
    .unwrap_or_else(|| "/bin/sh".into())
}

fn shell_environment(cmd: &mut CommandBuilder, thread: Id) {
    // Server launchers and multiplexer panes can point a new shell at an
    // unrelated dev server or terminal. Preserve the user's own tool setup.
    for (key, _) in std::env::vars_os() {
        let name = key.to_string_lossy().to_ascii_uppercase();
        if matches!(
            name.as_str(),
            "G3_TOKEN"
                | "G3_READ_TOKEN"
                | "PORT"
                | "ELECTRON_RENDERER_PORT"
                | "ELECTRON_RUN_AS_NODE"
                | "TMUX"
                | "TMUX_PANE"
                | "STY"
                | "WINDOW"
                | "ZELLIJ"
                | "ZELLIJ_SESSION_NAME"
                | "ZELLIJ_PANE_ID"
        ) || name.starts_with("T3CODE_")
            || name.starts_with("G3CODE_")
            || name.starts_with("VITE_")
        {
            cmd.env_remove(key);
        }
    }
    cmd.env("TERM", "xterm-256color");
    cmd.env("TERM_PROGRAM", "g3code");
    cmd.env("TERM_PROGRAM_VERSION", env!("CARGO_PKG_VERSION"));
    cmd.env("G3CODE_THREAD_ID", thread.to_string());
    cmd.env("T3CODE_THREAD_ID", thread.to_string());
    if cmd.get_env("COLORTERM").is_none_or(|s| s.is_empty()) {
        cmd.env("COLORTERM", "truecolor");
    }
    // A GUI or launchd startup on macOS can have no locale. In that
    // case readline treats UTF-8 bytes as editing commands.
    if cfg!(target_os = "macos")
        && ["LANG", "LC_CTYPE", "LC_ALL"]
            .iter()
            .all(|k| cmd.get_env(k).is_none_or(|s| s.is_empty()))
    {
        cmd.env("LC_CTYPE", "en_US.UTF-8");
    }
    // The PTY cannot answer fish's device query before the UI attaches.
    let features = cmd
        .get_env("fish_features")
        .unwrap_or_default()
        .to_string_lossy();
    if !features.contains("query-term") {
        let features = if features.is_empty() {
            "no-query-term".into()
        } else {
            format!("{features},no-query-term")
        };
        cmd.env("fish_features", features);
    }
}

impl Pty {
    pub fn spawn(
        thread: Id,
        cwd: &Path,
        project: Option<&Path>,
        size: PtySize,
        command: Option<&str>,
    ) -> Result<(Self, Box<dyn Read + Send>)> {
        let pair = native_pty_system().openpty(size)?;
        let shell = shell_path();
        let mut cmd = CommandBuilder::new(&shell);
        shell_environment(&mut cmd, thread);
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
        if let Some(run) = command {
            cmd.arg("-c");
            cmd.arg(run);
        } else {
            let name = shell.file_name().and_then(|name| name.to_str());
            if cfg!(target_os = "macos") && matches!(name, Some("bash" | "zsh")) {
                cmd.arg("-l");
            }
            if name == Some("zsh") {
                cmd.args(["-o", "nopromptsp"]);
            }
        }
        cmd.cwd(cwd);
        let reader = pair.master.try_clone_reader()?;
        let mut stream = pair.master.take_writer()?;
        let (writer, bytes) = std::sync::mpsc::sync_channel::<Vec<u8>>(128);
        std::thread::spawn(move || {
            while let Ok(data) = bytes.recv() {
                if stream.write_all(&data).is_err() {
                    break;
                }
            }
        });
        let child = pair.slave.spawn_command(cmd)?;
        Ok((
            Self {
                master: pair.master,
                writer,
                child,
                #[cfg(unix)]
                action: command.is_some(),
            },
            reader,
        ))
    }

    #[cfg(unix)]
    pub fn kill(&mut self, stop_on_settle: bool) {
        if stop_on_settle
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

    #[cfg(unix)]
    pub fn subprocess(&self) -> Option<String> {
        let pid = self.child.process_id()?;
        // Interactive shells transfer the foreground process group to the job.
        // Expose just the program name, never command arguments or environment.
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
