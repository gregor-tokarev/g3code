//! Hydrate process environment and `PATH` for GUI-launched and non-interactive sessions.
//!
//! Desktop apps launched via macOS LaunchServices or Linux desktop entries inherit
//! a minimal `PATH` (typically `/usr/bin:/bin:/usr/sbin:/sbin`) that omits user-level
//! installations of `claude`, `codex`, `node`, `gh`, Homebrew, and language toolchains.
use std::{
    collections::HashSet,
    ffi::{OsStr, OsString},
    path::{Path, PathBuf},
    sync::OnceLock,
};

static SHELL_PATH: OnceLock<OsString> = OnceLock::new();

/// Returns the user's real shell `PATH` captured before fallback tool directories
/// were appended, so shell-setup checks reflect what interactive shells actually see.
pub fn shell_path() -> OsString {
    SHELL_PATH
        .get()
        .cloned()
        .or_else(|| std::env::var_os("PATH"))
        .unwrap_or_default()
}

/// Hydrates `PATH` (and missing login-shell environment variables when launched
/// with a minimal GUI environment).
///
/// # Safety
///
/// Must be called while the process is strictly single-threaded (for example,
/// on the sole startup thread before starting Tokio, GPUI, or any background
/// worker threads), because this function mutates process environment variables
/// via [`std::env::set_var`].
pub unsafe fn hydrate_process_env() {
    let original_path = std::env::var_os("PATH");
    #[cfg(unix)]
    let shell_env = if is_minimal_path(original_path.as_deref()) {
        capture_login_shell_env()
    } else {
        None
    };
    #[cfg(not(unix))]
    let shell_env: Option<Vec<(OsString, OsString)>> = None;

    let mut shell_path_value: Option<OsString> = None;
    if let Some(entries) = shell_env {
        for (key, value) in entries {
            if key == "PATH" {
                if !value.is_empty() {
                    shell_path_value = Some(value);
                }
                continue;
            }
            if is_skipped_env_var(&key) || std::env::var_os(&key).is_some() {
                continue;
            }
            // SAFETY: called on the sole startup thread prior to starting Tokio/GPUI.
            unsafe { std::env::set_var(&key, &value) };
        }
    }

    let recorded = shell_path_value
        .clone()
        .or_else(|| original_path.clone())
        .unwrap_or_default();
    let _ = SHELL_PATH.set(recorded);

    let mut ordered: Vec<PathBuf> = Vec::new();
    let mut seen: HashSet<PathBuf> = HashSet::new();
    let push = |ordered: &mut Vec<PathBuf>, seen: &mut HashSet<PathBuf>, dir: PathBuf| {
        if !dir.as_os_str().is_empty() && seen.insert(dir.clone()) {
            ordered.push(dir);
        }
    };

    if let Some(ref sp) = shell_path_value {
        for dir in std::env::split_paths(sp) {
            push(&mut ordered, &mut seen, dir);
        }
    }
    if let Some(ref orig) = original_path {
        for dir in std::env::split_paths(orig) {
            push(&mut ordered, &mut seen, dir);
        }
    }
    let had_base_path = !ordered.is_empty();
    for dir in fallback_tool_dirs() {
        if dir.is_dir() {
            push(&mut ordered, &mut seen, dir);
        }
    }
    #[cfg(unix)]
    if !had_base_path {
        for dir in ["/usr/bin", "/bin", "/usr/sbin", "/sbin"] {
            let path = PathBuf::from(dir);
            if path.is_dir() {
                push(&mut ordered, &mut seen, path);
            }
        }
    }

    if let Ok(joined) = std::env::join_paths(&ordered)
        && original_path.as_deref() != Some(joined.as_os_str())
    {
        // SAFETY: called on the sole startup thread prior to starting Tokio/GPUI.
        unsafe { std::env::set_var("PATH", joined) };
    }
}

#[cfg(unix)]
fn is_minimal_path(path: Option<&OsStr>) -> bool {
    let Some(path) = path else {
        return true;
    };
    if path.is_empty() {
        return true;
    }
    let mut non_empty = std::env::split_paths(path)
        .filter(|dir| !dir.as_os_str().is_empty())
        .peekable();
    if non_empty.peek().is_none() {
        return true;
    }
    non_empty.all(|dir| {
        let Some(s) = dir.to_str() else {
            return false;
        };
        matches!(
            s,
            "/usr/bin"
                | "/bin"
                | "/usr/sbin"
                | "/sbin"
                | "/usr/local/bin"
                | "/usr/local/sbin"
                | "/Library/Apple/usr/bin"
                | "/System/Cryptexes/App/usr/bin"
                | "/usr/games"
                | "/usr/local/games"
                | "/snap/bin"
        ) || s.starts_with("/var/run/com.apple.security.cryptexd/")
    })
}

fn is_skipped_env_var(key: &OsStr) -> bool {
    let Some(name) = key.to_str() else {
        return true;
    };
    if name.is_empty() || name.contains('=') || name.contains('\0') {
        return true;
    }
    matches!(
        name,
        "PWD"
            | "OLDPWD"
            | "SHLVL"
            | "_"
            | "PS1"
            | "PS2"
            | "PROMPT"
            | "RPROMPT"
            | "TERM"
            | "POWERLEVEL9K_INSTANT_PROMPT"
            | "ZSH_TMUX_AUTOSTART"
            | "TERM_PROGRAM"
            | "TERM_PROGRAM_VERSION"
            | "TERM_SESSION_ID"
            | "ITERM_SESSION_ID"
            | "TMUX"
            | "TMUX_PANE"
            | "STY"
            | "SSH_CONNECTION"
            | "SSH_CLIENT"
            | "SSH_TTY"
            | "G3_TOKEN"
            | "G3_READ_TOKEN"
            | "G3_HOME"
            | "CLAUDECODE"
            | "CLAUDE_CODE_ENTRYPOINT"
            | "CODEX_THREAD_ID"
            | "CODEX_SESSION_ID"
            | "CODEX_TOOL_CALL_ID"
            | "T3CODE_THREAD_ID"
            | "G3CODE_THREAD_ID"
            | "XPC_SERVICE_NAME"
            | "XPC_FLAGS"
            | "__CF_USER_TEXT_ENCODING"
            | "__CFBundleIdentifier"
            | "APPLE_PUBSUB_SOCKET_RENDER"
            | "SECURITYSESSIONID"
            | "LAUNCH_DAEMON_SOCKET"
            | "DISPLAY"
            | "WAYLAND_DISPLAY"
            | "XDG_RUNTIME_DIR"
            | "DBUS_SESSION_BUS_ADDRESS"
    )
}

fn fallback_tool_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Some(home) = dirs::home_dir() {
        for rel in [
            ".local/bin",
            ".claude/local",
            ".codex/packages/standalone/current/bin",
            ".cargo/bin",
            ".bun/bin",
            ".volta/bin",
            ".local/share/mise/shims",
            ".asdf/shims",
            ".npm-global/bin",
            ".local/share/pnpm",
            "Library/pnpm",
            ".vite-plus/bin",
            ".local/share/vite-plus/bin",
            ".local/share/fnm/aliases/default/bin",
            ".fnm/aliases/default/bin",
        ] {
            dirs.push(home.join(rel));
        }
        if let Some(nvm_bin) = latest_nvm_bin(&home.join(".nvm/versions/node")) {
            dirs.push(nvm_bin);
        }
    }
    #[cfg(target_os = "macos")]
    {
        dirs.push(PathBuf::from("/opt/homebrew/bin"));
        dirs.push(PathBuf::from("/opt/homebrew/sbin"));
    }
    #[cfg(unix)]
    {
        dirs.push(PathBuf::from("/usr/local/bin"));
        dirs.push(PathBuf::from("/usr/local/sbin"));
    }
    // Keep desktop app bundles at the very end so CLI installations always win.
    #[cfg(target_os = "macos")]
    {
        dirs.push(PathBuf::from("/Applications/Codex.app/Contents/Resources"));
        if let Some(home) = dirs::home_dir() {
            dirs.push(home.join("Applications/Codex.app/Contents/Resources"));
        }
    }
    dirs
}

fn latest_nvm_bin(versions_dir: &Path) -> Option<PathBuf> {
    let entries = std::fs::read_dir(versions_dir).ok()?;
    let mut best: Option<([u32; 3], PathBuf)> = None;
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(name) = name.to_str() else {
            continue;
        };
        let stripped = name.strip_prefix('v').unwrap_or(name);
        let mut parts = stripped.split('.');
        let Ok(major) = parts.next().unwrap_or_default().parse::<u32>() else {
            continue;
        };
        let minor = parts
            .next()
            .and_then(|s| s.parse::<u32>().ok())
            .unwrap_or(0);
        let patch = parts
            .next()
            .and_then(|s| s.parse::<u32>().ok())
            .unwrap_or(0);
        let bin = entry.path().join("bin");
        if bin.is_dir()
            && best
                .as_ref()
                .is_none_or(|(ver, _)| [major, minor, patch] > *ver)
        {
            best = Some(([major, minor, patch], bin));
        }
    }
    best.map(|(_, bin)| bin)
}

#[cfg(unix)]
fn resolve_login_shell() -> PathBuf {
    let is_supported = |p: &Path| {
        p.is_absolute()
            && p.is_file()
            && matches!(
                p.file_name().and_then(OsStr::to_str),
                Some("zsh" | "bash" | "fish" | "sh" | "dash" | "ksh" | "mksh")
            )
    };
    if let Some(shell) = std::env::var_os("SHELL").map(PathBuf::from)
        && is_supported(&shell)
    {
        return shell;
    }
    if let Ok(Some(user)) = nix::unistd::User::from_uid(nix::unistd::getuid())
        && is_supported(&user.shell)
    {
        return user.shell;
    }
    #[cfg(target_os = "macos")]
    {
        let zsh = PathBuf::from("/bin/zsh");
        if zsh.is_file() {
            return zsh;
        }
    }
    PathBuf::from("/bin/sh")
}

#[cfg(unix)]
fn capture_login_shell_env() -> Option<Vec<(OsString, OsString)>> {
    use std::time::Duration;

    let shell = resolve_login_shell();
    let name = shell.file_name().and_then(OsStr::to_str).unwrap_or("sh");
    let attempts: &[(&[&str], &str)] = match name {
        "zsh" | "bash" => &[
            (
                &["-ilc"],
                "printf '__G3_ENV_START__'; (command env -0 2>/dev/null || command env); printf '__G3_ENV_END__'",
            ),
            (
                &["-lc"],
                "printf '__G3_ENV_START__'; (command env -0 2>/dev/null || command env); printf '__G3_ENV_END__'",
            ),
        ],
        "fish" => &[
            (
                &["-l", "-i", "-c"],
                "printf '__G3_ENV_START__'; command env -0 2>/dev/null; or command env; printf '__G3_ENV_END__'",
            ),
            (
                &["-l", "-c"],
                "printf '__G3_ENV_START__'; command env -0 2>/dev/null; or command env; printf '__G3_ENV_END__'",
            ),
        ],
        _ => &[(
            &["-lc"],
            "printf '__G3_ENV_START__'; (command env -0 2>/dev/null || command env); printf '__G3_ENV_END__'",
        )],
    };

    for (flags, script) in attempts {
        if let Some(vars) = run_shell_capture(&shell, flags, script, Duration::from_millis(2500)) {
            return Some(vars);
        }
    }
    None
}

#[cfg(unix)]
fn run_shell_capture(
    shell: &Path,
    flags: &[&str],
    script: &str,
    timeout: std::time::Duration,
) -> Option<Vec<(OsString, OsString)>> {
    use std::{
        io::{Read, Seek, SeekFrom},
        os::unix::ffi::OsStrExt,
        process::{Command, Stdio},
        time::{Duration, Instant},
    };

    // Redirect stdout to an anonymous temp file so we stay strictly
    // single-threaded (no reader threads) and never deadlock on pipe buffers.
    let mut output = tempfile::tempfile().ok()?;
    let stdout = output.try_clone().ok()?;
    let mut child = Command::new(shell)
        .args(flags)
        .arg(script)
        .env_remove("G3_TOKEN")
        .env_remove("G3_READ_TOKEN")
        .env("TERM", "dumb")
        .env("POWERLEVEL9K_INSTANT_PROMPT", "off")
        .env("ZSH_TMUX_AUTOSTART", "false")
        .stdin(Stdio::null())
        .stdout(Stdio::from(stdout))
        .stderr(Stdio::null())
        .spawn()
        .ok()?;

    let deadline = Instant::now() + timeout;
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) if Instant::now() < deadline => {
                std::thread::sleep(Duration::from_millis(10));
            }
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                break;
            }
        }
    }

    output.seek(SeekFrom::Start(0)).ok()?;
    let mut bytes = Vec::new();
    output.take(1024 * 1024).read_to_end(&mut bytes).ok()?;

    const START: &[u8] = b"__G3_ENV_START__";
    const END: &[u8] = b"__G3_ENV_END__";
    let start = bytes.windows(START.len()).position(|w| w == START)? + START.len();
    let end = bytes[start..].windows(END.len()).rposition(|w| w == END)? + start;
    let payload = &bytes[start..end];
    let sep = if payload.contains(&0) { b'\0' } else { b'\n' };

    let mut vars = Vec::new();
    for entry in payload.split(|&b| b == sep) {
        let Some(eq) = entry.iter().position(|&b| b == b'=') else {
            continue;
        };
        if eq == 0 {
            continue;
        }
        let key = OsStr::from_bytes(&entry[..eq]).to_os_string();
        let val = OsStr::from_bytes(&entry[eq + 1..]).to_os_string();
        vars.push((key, val));
    }
    (!vars.is_empty()).then_some(vars)
}
