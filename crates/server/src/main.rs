//! Headless Theater Show View server.
//!
//! Talks to QLab and Eos once, and relays everything to Theater Show View apps that
//! connect to it by address. Devices and notes are managed from any app that
//! connects with the edit passcode.
//!
//! ```text
//! theatershowview-server --data-dir /srv/cueview --network 10.98.1.0/24 --listen 10.98.10.5
//! THEATERSHOWVIEW_EDIT_PASSCODE=sm THEATERSHOWVIEW_VIEW_PASSCODE=crew theatershowview-server
//! theatershowview-server --show "/srv/shows/Chicago.theatershow"
//! ```
//!
//! The program was called `cueview-server` (then `theater-view-server`), with
//! `CUEVIEW_*` (then `THEATERVIEW_*`) variables; those still work when the
//! `THEATERSHOWVIEW_*` one isn't set.

use std::net::{IpAddr, SocketAddr};
use std::path::PathBuf;

use clap::Parser;
use cueview_core::server::{DEFAULT_PORT, ServerConfig};
use cueview_core::{Core, CoreConfig};

#[derive(Parser, Debug)]
#[command(version, about = "Theater Show View server: one connection to each show device, relayed to every Theater Show View app")]
struct Args {
    /// Address to accept apps on (e.g. this server's address on the general network). Default: all.
    #[arg(long, default_value = "0.0.0.0", env = "THEATERSHOWVIEW_LISTEN")]
    listen: IpAddr,

    /// Port apps connect to.
    #[arg(long, default_value_t = DEFAULT_PORT, env = "THEATERSHOWVIEW_PORT")]
    port: u16,

    /// Folder for devices.json and notes.json. Default: theatershowview-data (or
    /// theater-view-data or cueview-data, older defaults, if only one exists).
    #[arg(long, env = "THEATERSHOWVIEW_DATA_DIR")]
    data_dir: Option<PathBuf>,

    /// Only discover devices in this network (repeatable), e.g. 10.98.1.0/24.
    /// Bonjour is then limited to interfaces in these networks.
    #[arg(long = "network", value_name = "CIDR", env = "THEATERSHOWVIEW_NETWORKS", value_delimiter = ',')]
    networks: Vec<String>,

    /// Turn device scanning off (add devices by address from an app). Scans only ever run when an app asks.
    #[arg(long)]
    no_discovery: bool,

    /// Passcode for watching. Prefer the environment variable: command lines are visible to other users.
    #[arg(long, default_value = "", env = "THEATERSHOWVIEW_VIEW_PASSCODE", hide_env_values = true)]
    view_passcode: String,

    /// Passcode for editing notes and devices. If empty, anyone who may watch may also edit.
    #[arg(long, default_value = "", env = "THEATERSHOWVIEW_EDIT_PASSCODE", hide_env_values = true)]
    edit_passcode: String,

    /// Show file (.theatershow) to run: opened at every start and kept up to
    /// date as devices, cameras, boards and notes change. Created if missing.
    /// Without it, the show lives only in the data folder.
    #[arg(long, value_name = "FILE", env = "THEATERSHOWVIEW_SHOW")]
    show: Option<PathBuf>,

    /// Name shown in apps.
    #[arg(long, default_value = "Theater Show View server", env = "THEATERSHOWVIEW_NAME")]
    name: String,

    /// Port for talk, the built-in intercom (a Mumble server: TCP and UDP).
    #[arg(long, default_value_t = cueview_core::intercom::DEFAULT_PORT, env = "THEATERSHOWVIEW_TALK_PORT")]
    talk_port: u16,

    /// Turn talk off.
    #[arg(long, env = "THEATERSHOWVIEW_NO_TALK")]
    no_talk: bool,
}

/// Environment variables the server reads, without their prefix.
const ENV_NAMES: [&str; 10] =
    ["LISTEN", "PORT", "DATA_DIR", "NETWORKS", "VIEW_PASSCODE", "EDIT_PASSCODE", "NAME", "SHOW", "TALK_PORT", "NO_TALK"];

/// Copy each old `THEATERVIEW_*` or `CUEVIEW_*` variable to its
/// `THEATERSHOWVIEW_*` name when that isn't set.
fn adopt_old_env_names() {
    for name in ENV_NAMES {
        let new = format!("THEATERSHOWVIEW_{name}");
        if std::env::var_os(&new).is_some() {
            continue;
        }
        let old = std::env::var_os(format!("THEATERVIEW_{name}"))
            .or_else(|| std::env::var_os(format!("CUEVIEW_{name}")));
        if let Some(old) = old {
            // SAFETY: called first thing in main, before any other thread exists.
            unsafe { std::env::set_var(new, old) };
        }
    }
}

const DATA_DIR: &str = "theatershowview-data";
/// Earlier defaults, newest first.
const OLD_DATA_DIRS: [&str; 2] = ["theater-view-data", "cueview-data"];

fn main() {
    adopt_old_env_names();
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("info")).init();
    let args = Args::parse();
    let runtime = tokio::runtime::Builder::new_multi_thread().enable_all().build().expect("tokio runtime");
    if let Err(e) = runtime.block_on(run(args)) {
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
    let data_dir = args.data_dir.unwrap_or_else(|| {
        let new = PathBuf::from(DATA_DIR);
        if new.exists() {
            return new;
        }
        OLD_DATA_DIRS.iter().map(PathBuf::from).find(|old| old.is_dir()).unwrap_or(new)
    });
    // The show file is always up to date (autosaved), so it is opened at every start.
    let show_file = args.show;
    if let Some(file) = &show_file
        && file.exists()
    {
        let name = cueview_core::show::open(&data_dir, file)?;
        log::info!("show: {name} ({})", file.display());
    }
    let core = Core::start(
        CoreConfig { data_dir: Some(data_dir), networks, discovery: !args.no_discovery },
        vec![],
    );
    if let Some(file) = &show_file {
        if !file.exists() {
            let info = core.save_show(Some(file), Some(false))?;
            log::info!("show: {} (new file {})", info.name, file.display());
        }
        core.set_autosave(true);
    }
    let server = cueview_core::server::start(
        core.clone(),
        ServerConfig {
            listen: SocketAddr::new(args.listen, args.port),
            view_passcode: args.view_passcode,
            edit_passcode: args.edit_passcode,
            name: args.name,
            talk_port: (!args.no_talk).then_some(args.talk_port),
        },
    )
    .await?;
    log::info!("apps connect to this computer's address, port {} (TCP; camera video also uses UDP {0})", server.addr.port());
    match core.intercom.state() {
        t if t["running"] == true => log::info!("talk (Mumble apps too): port {} (TCP and UDP)", t["port"]),
        t if !args.no_talk => log::warn!("{}", t["error"].as_str().unwrap_or("talk didn't start")),
        _ => {}
    }
    if cueview_core::web::available() {
        log::info!("TV screens: open http://<this computer's address>:{}/ in a browser", server.addr.port());
    }
    tokio::signal::ctrl_c().await.map_err(|e| e.to_string())?;
    log::info!("shutting down");
    server.stop();
    core.shutdown();
    Ok(())
}
