mod cli;
mod client;
#[cfg(target_os = "linux")]
mod gtk_folder;
mod ui;
mod updater;
mod usage;

use anyhow::Result;
use clap::Parser;

fn main() -> Result<()> {
    let result = start();
    if let Err(error) = &result
        && error.is::<cli::NeedsInput>()
    {
        eprintln!("{error}");
        std::process::exit(2);
    }
    result
}

fn start() -> Result<()> {
    #[cfg(unix)]
    if std::env::args_os().nth(1).as_deref() == Some(g3_server::PROVIDER_HOST_ARG.as_ref()) {
        return g3_server::run_provider_host();
    }
    #[cfg(unix)]
    if std::env::args_os().nth(1).as_deref() == Some(g3_server::PTY_HOLDER_ARG.as_ref()) {
        return g3_server::run_pty_holder();
    }
    #[cfg(target_os = "linux")]
    if std::env::args_os().nth(1).as_deref() == Some(gtk_folder::ARG.as_ref()) {
        return gtk_folder::run_dialog();
    }
    let args = cli::Args::parse();
    if args.command.is_none() && args.connect.is_none() {
        updater::register_startup();
    }
    if args.connect.is_some() && matches!(args.command, Some(cli::Command::Usage(_))) {
        anyhow::bail!("Read usage on the host without --connect or G3_URL.");
    }
    if args.connect.is_some()
        && matches!(
            args.command,
            Some(cli::Command::Pair(_) | cli::Command::Auth(_))
        )
    {
        anyhow::bail!("Manage access on the host without --connect or G3_URL.");
    }
    // SAFETY: still on the sole startup thread, before Tokio, the server,
    // and GPUI spawn any worker threads.
    unsafe { g3_server::hydrate_process_env() };
    if let Some(cli::Command::Triage(triage)) = &args.command {
        anyhow::ensure!(
            args.connect.is_none(),
            "Run triage on the affected machine without --connect or G3_URL."
        );
        return triage.run(&args.base_dir.unwrap_or(g3_server::data_dir()?));
    }
    #[cfg(target_os = "linux")]
    if args.command.is_none() {
        // GPUI's WGPU backend applies additional contrast to grayscale glyphs.
        // Match the weight of Inter in the Linux desktop at 1x. Keep explicit
        // overrides, including any preferences for subpixel antialiasing.
        for (key, value) in [
            ("ZED_FONTS_GAMMA", "1.3"),
            ("ZED_FONTS_GRAYSCALE_ENHANCED_CONTRAST", "0"),
        ] {
            if std::env::var_os(key).is_none() {
                // SAFETY: still on the sole startup thread, before Tokio, the
                // server, and the UI start any workers or initialize libraries.
                unsafe { std::env::set_var(key, value) };
            }
        }
    }
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()?;
    let _guard = runtime.enter();
    let base = args.base_dir.unwrap_or(g3_server::data_dir()?);
    #[cfg(target_os = "linux")]
    if args.command.is_none()
        && args.connect.is_none()
        && runtime.block_on(ui::linux_links::forward(&base, args.path.as_deref()))?
    {
        return Ok(());
    }
    #[cfg(unix)]
    if args.connect.is_none() && args.command.is_some() {
        if let Some(client) = runtime.block_on(client::Client::running_host(&base))?
            && let Some(command) = args.command
        {
            return runtime.block_on(cli::run(client, command));
        }
        if matches!(
            args.command,
            Some(
                cli::Command::Pair(_)
                    | cli::Command::Auth(_)
                    | cli::Command::Usage(_)
                    | cli::Command::Environment { .. }
            )
        ) {
            anyhow::bail!("Start G3 Code or g3-server on this machine first.");
        }
        if matches!(args.command, Some(cli::Command::Workflow { .. })) {
            anyhow::bail!("Open G3 Code on this machine or use --connect with a running server.");
        }
        if matches!(args.command, Some(cli::Command::Thread(_))) {
            anyhow::bail!(
                "Start G3 Code or g3-server first, or use --connect with a running host."
            );
        }
    }
    if args.command.is_none() && args.connect.is_none() {
        if base.join("remote-only").try_exists()? {
            return ui::launch(client::Client::chooser(base), args.path);
        }
        #[cfg(target_os = "macos")]
        prewarm_metal_device(&runtime);
        let pending = client::Client::start_desktop_async(base);
        return ui::launch_pending(pending, args.path);
    }
    let client = client::Client::start(base, args.connect, args.command.is_none())?;
    match args.command {
        Some(cmd) => runtime.block_on(async move {
            let local = client.local.clone();
            let result = cli::run(client, cmd).await;
            if let Some(server) = local {
                server.shutdown_runs().await;
            }
            result
        }),
        None => ui::launch(client, args.path),
    }
}

#[cfg(target_os = "macos")]
fn prewarm_metal_device(runtime: &tokio::runtime::Runtime) {
    // Initialize the default Metal device on a worker thread while the main
    // thread sets up AppKit and HIToolbox, overlapping IOKit/Metal driver
    // discovery with `MacPlatform::new()`.
    runtime.spawn_blocking(|| {
        #[link(name = "Metal", kind = "framework")]
        unsafe extern "C" {
            fn MTLCreateSystemDefaultDevice() -> *mut std::ffi::c_void;
        }
        #[link(name = "CoreFoundation", kind = "framework")]
        unsafe extern "C" {
            fn CFRelease(cf: *const std::ffi::c_void);
        }
        unsafe {
            let dev = MTLCreateSystemDefaultDevice();
            if !dev.is_null() {
                CFRelease(dev);
            }
        }
    });
}
