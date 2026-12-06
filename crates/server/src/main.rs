//! Headless Theater Show View server.
//!
//! Talks to QLab and Eos once, and relays everything to Theater Show View apps that
//! connect to it by address. Devices and notes are managed from any app that
//! connects with the edit passcode.
//!
//! ```text
//! cueview-server --data-dir /srv/cueview --network 10.98.1.0/24 --listen 10.98.10.5
//! CUEVIEW_EDIT_PASSCODE=sm CUEVIEW_VIEW_PASSCODE=crew cueview-server
//! ```

use std::net::{IpAddr, SocketAddr};
use std::path::PathBuf;

use clap::Parser;
use cueview_core::server::{DEFAULT_PORT, ServerConfig};
use cueview_core::{Core, CoreConfig};

#[derive(Parser, Debug)]
#[command(version, about = "Theater Show View server: one connection to each show device, relayed to every Theater Show View app")]
struct Args {
    /// Address to accept apps on (e.g. this server's address on the general network). Default: all.
    #[arg(long, default_value = "0.0.0.0", env = "CUEVIEW_LISTEN")]
    listen: IpAddr,

    /// Port apps connect to.
    #[arg(long, default_value_t = DEFAULT_PORT, env = "CUEVIEW_PORT")]
    port: u16,

    /// Folder for devices.json and notes.json.
    #[arg(long, default_value = "cueview-data", env = "CUEVIEW_DATA_DIR")]
    data_dir: PathBuf,

    /// Only discover devices in this network (repeatable), e.g. 10.98.1.0/24.
    /// Bonjour is then limited to interfaces in these networks.
    #[arg(long = "network", value_name = "CIDR", env = "CUEVIEW_NETWORKS", value_delimiter = ',')]
    networks: Vec<String>,

    /// Turn device scanning off (add devices by address from an app). Scans only ever run when an app asks.
    #[arg(long)]
    no_discovery: bool,

    /// Passcode for watching. Prefer the environment variable: command lines are visible to other users.
    #[arg(long, default_value = "", env = "CUEVIEW_VIEW_PASSCODE", hide_env_values = true)]
    view_passcode: String,

    /// Passcode for editing notes and devices. If empty, anyone who may watch may also edit.
    #[arg(long, default_value = "", env = "CUEVIEW_EDIT_PASSCODE", hide_env_values = true)]
    edit_passcode: String,

    /// Name shown in apps.
    #[arg(long, default_value = "Theater Show View server", env = "CUEVIEW_NAME")]
    name: String,
}

#[tokio::main]
async fn main() {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("info")).init();
    let args = Args::parse();
    if let Err(e) = run(args).await {
        log::error!("{e}");
        std::process::exit(1);
    }
}

async fn run(args: Args) -> Result<(), String> {
    let networks = cueview_core::net::parse_list(&args.networks)?;
    if args.edit_passcode.is_empty() {
        log::warn!("no edit passcode set: every app that can connect may edit notes and devices");
    }
    if !networks.is_empty() {
        let list: Vec<String> = networks.iter().map(|n| n.to_string()).collect();
        log::info!("discovery limited to {}", list.join(", "));
    }
    let core = Core::start(
        CoreConfig { data_dir: Some(args.data_dir), networks, discovery: !args.no_discovery },
        vec![],
    );
    let server = cueview_core::server::start(
        core.clone(),
        ServerConfig {
            listen: SocketAddr::new(args.listen, args.port),
            view_passcode: args.view_passcode,
            edit_passcode: args.edit_passcode,
            name: args.name,
        },
    )
    .await?;
    log::info!("apps connect to this computer's address, port {}", server.addr.port());
    tokio::signal::ctrl_c().await.map_err(|e| e.to_string())?;
    log::info!("shutting down");
    server.stop();
    core.shutdown();
    Ok(())
}
