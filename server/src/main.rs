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
    #[arg(long, default_value = "127.0.0.1:3775")]
    listen: SocketAddr,
    #[arg(long, env = "G3_HOME")]
    base_dir: Option<PathBuf>,
}

fn main() -> Result<()> {
    #[cfg(unix)]
    if std::env::args_os().nth(1).as_deref() == Some(g3_server::PTY_HOLDER_ARG.as_ref()) {
        return g3_server::run_pty_holder();
    }
    run()
}

#[tokio::main(worker_threads = 2)]
async fn run() -> Result<()> {
    let args = Args::parse();
    let root = args.base_dir.unwrap_or(data_dir()?);
    #[cfg(unix)]
    if args.ssh_stdio {
        return transport::local::ssh(root).await;
    }
    let token = std::env::var("G3_TOKEN").context("G3_TOKEN is required for network access")?;
    let listener = tokio::net::TcpListener::bind(args.listen).await?;
    let server = Server::open(root.clone())?;
    #[cfg(unix)]
    let _local = transport::local::listen(server.clone(), &root).ok();
    server.enable_scheduling();
    eprintln!("G3 Code listening at ws://{}/ws", listener.local_addr()?);
    tokio::select! {
        result=transport::serve(server,listener,token)=>result,
        result=tokio::signal::ctrl_c()=>Ok(result?),
    }
}
