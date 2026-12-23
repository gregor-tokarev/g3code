//! The provider inherits its normal stdio. An independent pipe is held for
//! the lifetime of the G3 run, including approvals and background hand-offs.
//! If G3 is killed, the pipe closes even when the provider ignores stdin EOF.
use super::*;
use nix::{
    errno::Errno,
    fcntl::{FcntlArg, FdFlag, fcntl},
    libc,
    sys::signal::Signal,
    unistd::{getpgrp, getpid, read},
};
use std::{
    io,
    os::{
        fd::AsRawFd,
        unix::{fs::MetadataExt, process::ExitStatusExt},
    },
    path::{Path, PathBuf},
    process,
    sync::Mutex,
};

pub const PROVIDER_HOST_ARG: &str = "--g3-provider-host";

pub(super) fn spawn(
    provider: &Command,
    config: Option<&Path>,
) -> Result<(tokio::process::Child, io::PipeWriter)> {
    let (monitor, lease) = io::pipe()?;
    let fd = monitor.as_raw_fd();
    let base = provider.as_std();
    // Keep using the running version after a package upgrade or rename.
    #[cfg(target_os = "linux")]
    let executable = PathBuf::from("/proc/self/exe");
    #[cfg(not(target_os = "linux"))]
    let executable =
        std::env::current_exe().context("G3 was moved or updated. Restart G3 to continue.")?;
    let mut host = Command::new(&executable);
    host.arg(PROVIDER_HOST_ARG)
        .arg(fd.to_string())
        .arg(config.unwrap_or_else(|| Path::new("")))
        .arg(base.get_program())
        .args(base.get_args())
        .process_group(0)
        .kill_on_drop(true);
    copy_environment(base, &mut host);
    // SAFETY: the reader stays alive through spawn. Clear close-on-exec
    // only in this child, using the async-signal-safe fcntl.
    unsafe {
        host.pre_exec(move || {
            if libc::fcntl(fd, libc::F_SETFD, 0) == -1 {
                return Err(io::Error::last_os_error());
            }
            Ok(())
        });
    }
    let child = match host.spawn() {
        Err(_) if !executable.is_file() => {
            bail!("G3 was moved or updated. Restart G3 to continue.")
        }
        result => result.context(
            "Could not start the G3 provider host. Check the workspace and G3 installation",
        )?,
    };
    Ok((child, lease))
}

pub fn run_provider_host() -> Result<()> {
    let mut args = std::env::args_os().skip(2);
    let fd: i32 = args
        .next()
        .and_then(|s| s.to_str()?.parse().ok())
        .context("Missing provider pipe")?;
    anyhow::ensure!(
        fd > 2 && getpgrp() == getpid(),
        "Invalid provider process group"
    );
    fcntl(fd, FcntlArg::F_SETFD(FdFlag::FD_CLOEXEC))?;
    // NamedTempFile normally cleans up in G3. On a hard crash, remove only
    // the original G3-owned file, never a path supplied by a provider flag.
    let config = args.next().map(PathBuf::from).and_then(|path| {
        let meta = path.symlink_metadata().ok()?;
        (meta.is_file()
            && meta.uid() == nix::unistd::geteuid().as_raw()
            && path.file_name()?.to_str()?.starts_with("g3-claude-"))
        .then_some((path, meta))
    });
    let program = args.next().context("Missing provider executable")?;
    // Serialize exit with emergency cleanup. Otherwise the provider can
    // exit on the first signal before we reach its separate shell groups.
    static EXIT: Mutex<()> = Mutex::new(());
    std::thread::Builder::new().spawn(move || {
        while matches!(read(fd, &mut [0]), Err(Errno::EINTR)) {}
        let _exit = EXIT.lock();
        let root = process::id();
        let mut tree = crate::resources::Descendants::default();
        tree.capture(root);
        tree.signal(Signal::SIGKILL);
        if let Some((path, original)) = config
            && let Ok(now) = path.symlink_metadata()
            && (now.dev(), now.ino()) == (original.dev(), original.ino())
        {
            let _ = std::fs::remove_file(path);
        }
        signal_group(root, Signal::SIGKILL);
        process::exit(1);
    })?;
    let status = process::Command::new(program)
        .args(args)
        .status()
        .context("Cannot start the provider. Check its installation and permissions.")?;
    let _exit = EXIT.lock();
    process::exit(
        status
            .code()
            .or_else(|| status.signal().map(|signal| 128 + signal))
            .unwrap_or(1),
    )
}
