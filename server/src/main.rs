use anyhow::{Context, Result};
use clap::Parser;
use g3_server::{Server, data_dir, transport};
use std::{net::SocketAddr, path::PathBuf};

#[derive(Parser)]
#[command(
    version,
    about = "Run a G3 Code server. Set G3_TOKEN in the environment and connect with g3code --connect ws://127.0.0.1:3775/ws."
)]
struct Args {
    /// Use an already authenticated SSH channel, with no network listener.
    #[cfg(unix)]
    #[arg(long)]
    ssh_stdio: bool,
    /// Detached, local-socket-only engine for SSH sessions.
    #[cfg(unix)]
    #[arg(long, hide = true, conflicts_with_all = ["ssh_stdio", "pairing_link_file"])]
    ssh_worker: bool,
    #[arg(long, default_value = "127.0.0.1:3775")]
    listen: SocketAddr,
    /// Write a single-use standard pairing link to a new private file (valid for five minutes).
    #[arg(long)]
    #[cfg_attr(unix, arg(conflicts_with = "ssh_stdio"))]
    pairing_link_file: Option<PathBuf>,
    /// Allow the recipient to reconnect for up to 30 days while this server is running.
    #[arg(long, requires = "pairing_link_file")]
    allow_reconnect: bool,
    #[arg(long, env = "G3_HOME")]
    base_dir: Option<PathBuf>,
}

fn main() -> Result<()> {
    #[cfg(unix)]
    if std::env::args_os().nth(1).as_deref() == Some(g3_server::PROVIDER_HOST_ARG.as_ref()) {
        return g3_server::run_provider_host();
    }
    #[cfg(unix)]
    if std::env::args_os().nth(1).as_deref() == Some(g3_server::PTY_HOLDER_ARG.as_ref()) {
        return g3_server::run_pty_holder();
    }
    let args = Args::parse();
    #[cfg(unix)]
    let force_shell = args.ssh_stdio;
    #[cfg(not(unix))]
    let force_shell = false;
    // SAFETY: still on the sole startup thread before #[tokio::main] starts
    // the async runtime or spawns any worker threads.
    unsafe { g3_server::hydrate_process_env_with_options(force_shell) };
    #[cfg(unix)]
    if args.ssh_stdio {
        // Tokio uses a blocking read for stdin. Once the worker socket
        // closes we must let SSH see EOF even if its input pipe is open.
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?;
        let result = runtime.block_on(transport::local::ssh(args.base_dir.unwrap_or(data_dir()?)));
        runtime.shutdown_background();
        return result;
    }
    run(args)
}

#[tokio::main(worker_threads = 2)]
async fn run(args: Args) -> Result<()> {
    let root = args.base_dir.unwrap_or(data_dir()?);
    #[cfg(unix)]
    if args.ssh_worker {
        return transport::local::ssh_worker(root).await;
    }
    let token = std::env::var("G3_TOKEN").context("G3_TOKEN is required for network access")?;
    let listener = tokio::net::TcpListener::bind(args.listen).await?;
    let server = Server::open(root.clone())?;
    // Reuse the desktop invitation listener. Its temporary credentials never
    // authenticate to the standalone server or its MCP endpoint.
    let _sharing = if let Some(path) = args.pairing_link_file {
        use std::io::Write;
        use transport::pairing::{DesktopAccess, Scope};
        let sharing = DesktopAccess::start(server.clone())?;
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        let mut file = options.open(path)?;
        writeln!(
            file,
            "{}",
            sharing.create_link(
                String::new(),
                Scope::STANDARD.to_vec(),
                args.allow_reconnect
            )
        )?;
        Some(sharing)
    } else {
        None
    };
    #[cfg(unix)]
    let _local =
        transport::local::listen_with_sharing(server.clone(), &root, _sharing.as_ref()).ok();
    server.enable_scheduling();
    eprintln!("G3 Code listening at ws://{}/ws", listener.local_addr()?);
    let result = tokio::select! {
        result=transport::serve(server.clone(),listener,token)=>result,
        result=transport::shutdown_signal()=>result.map_err(Into::into),
    };
    tokio::join!(server.shutdown_runs(), server.release_temporary_links());
    result
}
