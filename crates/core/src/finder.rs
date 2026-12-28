//! Finding Theater Show View servers on the local network, for the apps'
//! Connect panel.
//!
//! A server announces itself with Bonjour as `_theatershowview._tcp`, and
//! answers `GET /server-info` with its name. Apps look both ways at once:
//! Bonjour finds a server on any port; asking the default port on every
//! address of the local subnet works where Bonjour can't get through
//! (iPhones and iPads, which keep apps off multicast, and Android without a
//! multicast lock).

use std::collections::BTreeMap;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::time::{Duration, Instant};

use futures::StreamExt;
use mdns_sd::{IfKind, ServiceDaemon, ServiceEvent, ServiceInfo};
use serde::Serialize;
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;

use crate::server::DEFAULT_PORT;

pub const SERVICE_TYPE: &str = "_theatershowview._tcp.local.";
/// What `GET /server-info` answers with, so a scan knows a server when it sees one.
pub const APP: &str = "theatershowview";
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

const CONNECT_TIMEOUT: Duration = Duration::from_millis(700);
const REPLY_TIMEOUT: Duration = Duration::from_millis(1500);
const CONCURRENCY: usize = 256;

/// The body of `GET /server-info`. `id` is new each time the server starts:
/// a server on two networks (Wi-Fi and cable) is still listed once.
pub fn info(name: &str, id: &str, talk: bool) -> Value {
    json!({ "app": APP, "name": name, "id": id, "version": VERSION, "talk": talk })
}

/// A new server id, for [`info`] and [`Announcer::start`].
pub fn new_id() -> String {
    uuid::Uuid::new_v4().simple().to_string()
}

/// A server's announcement on the network. Dropping it says goodbye, so apps
/// stop listing the server straight away.
pub struct Announcer {
    daemon: ServiceDaemon,
    fullname: String,
}

impl Announcer {
    pub fn start(name: &str, id: &str, port: u16) -> Result<Self, String> {
        let name = if name.trim().is_empty() { "Theater Show View server" } else { name.trim() };
        let daemon = ServiceDaemon::new().map_err(|e| e.to_string())?;
        // Apps given 127.0.0.1 would connect to themselves. IPv4 only: an
        // answer from an IPv6 socket carries only IPv6 addresses, and apps
        // connect by IPv4 (see the talk server's Bonjour).
        let _ = daemon.disable_interface(vec![IfKind::LoopbackV4, IfKind::LoopbackV6, IfKind::IPv6]);
        let props = [("name", name), ("id", id), ("version", VERSION)];
        let info = ServiceInfo::new(SERVICE_TYPE, name, &host_name(name), (), port, &props[..])
            .map_err(|e| e.to_string())?
            .enable_addr_auto();
        let fullname = info.get_fullname().to_string();
        daemon.register(info).map_err(|e| e.to_string())?;
        log::info!("server announced on the local network as {name:?} (Bonjour)");
        Ok(Self { daemon, fullname })
    }
}

impl Drop for Announcer {
    fn drop(&mut self) {
        if let Ok(done) = self.daemon.unregister(&self.fullname) {
            let _ = done.recv_timeout(Duration::from_secs(1));
        }
        let _ = self.daemon.shutdown();
    }
}

/// A host name for the announcement's address records, answered by this
/// announcer alone: not the computer's own name, which the system answers
/// too. The random part keeps two servers on one network apart.
fn host_name(name: &str) -> String {
    let mut label: String = name
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c.to_ascii_lowercase() } else { '-' })
        .collect::<String>()
        .split('-')
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join("-");
    label.truncate(40);
    if label.is_empty() {
        label = "theatershowview".into();
    }
    let id = uuid::Uuid::new_v4();
    let b = id.as_bytes();
    format!("{label}-{:02x}{:02x}.local.", b[0], b[1])
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct FoundServer {
    pub name: String,
    pub host: String,
    pub port: u16,
    /// What to type in the server address: the host, with the port when it isn't the usual one.
    pub address: String,
    pub version: String,
    /// The same on every address of one server (empty from older servers).
    #[serde(skip)]
    pub id: String,
}

impl FoundServer {
    fn new(name: String, ip: Ipv4Addr, port: u16, version: String, id: String) -> Self {
        let host = ip.to_string();
        let address = if port == DEFAULT_PORT { host.clone() } else { format!("{host}:{port}") };
        let name = if name.trim().is_empty() { host.clone() } else { name.trim().to_string() };
        Self { name, host, port, address, version, id }
    }
}

/// Servers on the local network, found within about `wait`, by name.
pub async fn find(wait: Duration) -> Vec<FoundServer> {
    let bonjour = tokio::task::spawn_blocking(move || browse(wait));
    let scanned = scan(DEFAULT_PORT).await;
    let mut found: BTreeMap<String, FoundServer> = BTreeMap::new();
    // The scan's answers first: they have the server's current name.
    for s in scanned.into_iter().chain(bonjour.await.unwrap_or_default()) {
        let key = if s.id.is_empty() { s.address.clone() } else { s.id.clone() };
        found.entry(key).or_insert(s);
    }
    let mut v: Vec<FoundServer> = found.into_values().collect();
    v.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()).then(a.host.cmp(&b.host)));
    v
}

fn browse(wait: Duration) -> Vec<FoundServer> {
    let Ok(daemon) = ServiceDaemon::new() else { return vec![] };
    let _ = daemon.disable_interface(vec![IfKind::LoopbackV4, IfKind::LoopbackV6, IfKind::IPv6]);
    let Ok(rx) = daemon.browse(SERVICE_TYPE) else {
        let _ = daemon.shutdown();
        return vec![];
    };
    let until = Instant::now() + wait;
    let mut out = Vec::new();
    while let Some(left) = until.checked_duration_since(Instant::now()) {
        match rx.recv_timeout(left.min(Duration::from_millis(300))) {
            Ok(ServiceEvent::ServiceResolved(info)) => {
                let mut addrs: Vec<Ipv4Addr> = info.get_addresses_v4().into_iter().collect();
                addrs.sort_by_key(|a| (a.is_link_local(), *a));
                let Some(ip) = addrs.first() else { continue };
                let name = info.get_property_val_str("name").map(str::to_string).unwrap_or_else(|| {
                    info.get_fullname().split("._theatershowview").next().unwrap_or_default().replace("\\032", " ")
                });
                let version = info.get_property_val_str("version").unwrap_or_default().to_string();
                let id = info.get_property_val_str("id").unwrap_or_default().to_string();
                out.push(FoundServer::new(name, *ip, info.get_port(), version, id));
            }
            Ok(_) | Err(mdns_sd::RecvTimeoutError::Timeout) => {}
            Err(mdns_sd::RecvTimeoutError::Disconnected) => break,
        }
    }
    let _ = daemon.stop_browse(SERVICE_TYPE);
    let _ = daemon.shutdown();
    out
}

/// Every address of this device's subnets (at most a /24 around each of its
/// addresses: servers are near), asked on `port`.
async fn scan(port: u16) -> Vec<FoundServer> {
    let mut targets = Vec::new();
    for iface in if_addrs::get_if_addrs().unwrap_or_default() {
        let if_addrs::IfAddr::V4(v4) = &iface.addr else { continue };
        if v4.ip.is_loopback() || !iface.is_oper_up() || iface.is_p2p() {
            continue;
        }
        for ip in crate::discovery::hosts_in(v4.ip, v4.prefixlen.max(24)) {
            if !targets.contains(&ip) {
                targets.push(ip);
            }
        }
    }
    futures::stream::iter(targets)
        .map(|ip| ask(ip, port))
        .buffer_unordered(CONCURRENCY)
        .filter_map(|s| async move { s })
        .collect()
        .await
}

async fn ask(ip: Ipv4Addr, port: u16) -> Option<FoundServer> {
    let addr = SocketAddr::new(IpAddr::V4(ip), port);
    let mut s = tokio::time::timeout(CONNECT_TIMEOUT, TcpStream::connect(addr)).await.ok()?.ok()?;
    s.write_all(format!("GET /server-info HTTP/1.0\r\nHost: {ip}\r\n\r\n").as_bytes()).await.ok()?;
    let mut buf = Vec::with_capacity(1024);
    let _ = tokio::time::timeout(REPLY_TIMEOUT, async {
        let mut chunk = [0u8; 1024];
        while buf.len() < 16 * 1024 {
            match s.read(&mut chunk).await {
                Ok(0) | Err(_) => break,
                Ok(n) => buf.extend_from_slice(&chunk[..n]),
            }
        }
    })
    .await;
    let text = String::from_utf8_lossy(&buf);
    let body = text.split_once("\r\n\r\n")?.1;
    let v: Value = serde_json::from_str(body.trim()).ok()?;
    (v["app"] == APP).then(|| {
        FoundServer::new(
            v["name"].as_str().unwrap_or_default().to_string(),
            ip,
            port,
            v["version"].as_str().unwrap_or_default().to_string(),
            v["id"].as_str().unwrap_or_default().to_string(),
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_carry_the_port_only_when_unusual() {
        let ip = Ipv4Addr::new(10, 0, 0, 5);
        let found = |name: &str, port| FoundServer::new(name.into(), ip, port, String::new(), String::new());
        assert_eq!(found("Booth", DEFAULT_PORT).address, "10.0.0.5");
        assert_eq!(found("", 5000).address, "10.0.0.5:5000");
        assert_eq!(found(" ", 5000).name, "10.0.0.5");
    }

    /// Needs a server on this network: `--port 47101` finds it by scanning
    /// that port; Bonjour finds it on any port. Run with --ignored.
    #[tokio::test]
    #[ignore]
    async fn finds_servers_here() {
        let browse = tokio::task::spawn_blocking(|| browse(Duration::from_secs(3)));
        println!("scan 47101: {:?}", scan(47101).await);
        println!("bonjour: {:?}", browse.await.unwrap());
        println!("find: {:?}", find(Duration::from_secs(3)).await);
    }

    #[test]
    fn host_names_are_dns_labels() {
        let h = host_name("Eric's Mac mini");
        assert!(h.starts_with("eric-s-mac-mini-") && h.ends_with(".local."), "{h}");
    }
}
