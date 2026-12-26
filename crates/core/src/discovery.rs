//! Device discovery, run on demand ("Scan for devices"), never in the background.
//!
//! A scan does both, at once:
//! * Bonjour (`_qlab._tcp`) via `mdns-sd`, listening for a few seconds on every
//!   interface for QLab machines announcing themselves.
//! * A probe sweep of every local IPv4 subnet for QLab (53000/TCP), Eos
//!   (3037/TCP) and TheatreMix (32000/UDP). Each candidate is checked by
//!   speaking the real protocol, so only genuine devices are listed.
//!
//! What was found stays listed until the app restarts. Link-local
//! (169.254.x.x) networks are included: that's often how a console is cabled
//! directly to a laptop.

use std::collections::{HashMap, HashSet};
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures::StreamExt;
use serde::Serialize;
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;

use crate::Emit;
use crate::device::DeviceKind;
use crate::net::Net;
use crate::osc::{SlipDecoder, arg_str, msg, slip_encode};

/// How long a scan listens for Bonjour announcements.
const BONJOUR_FOR: Duration = Duration::from_secs(8);
const CONNECT_TIMEOUT: Duration = Duration::from_millis(600);
const REPLY_TIMEOUT: Duration = Duration::from_millis(1500);
const CONCURRENCY: usize = 256;
/// Largest number of hosts swept per interface (a /20). Bigger subnets are
/// swept in the /20 around our own address.
const MAX_PREFIX_SWEEP: u8 = 20;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Found {
    pub kind: DeviceKind,
    pub name: String,
    pub host: String,
    pub port: u16,
    pub via: &'static str,
}

pub struct Discovery {
    found: Mutex<HashMap<(DeviceKind, String), Found>>,
    /// mDNS fullname → key, so removals can be applied.
    mdns_names: Mutex<HashMap<String, (DeviceKind, String)>>,
    scanning: AtomicBool,
    stopped: AtomicBool,
    /// Scans allowed at all (off in client mode, or with --no-discovery).
    enabled: bool,
    emit: Arc<dyn Emit>,
    /// When non-empty, discovery only looks inside these networks.
    networks: Vec<Net>,
}

impl Discovery {
    pub fn new(emit: Arc<dyn Emit>, networks: Vec<Net>, enabled: bool) -> Arc<Self> {
        Arc::new(Self {
            found: Mutex::default(),
            mdns_names: Mutex::default(),
            scanning: AtomicBool::new(false),
            stopped: AtomicBool::new(false),
            enabled,
            emit,
            networks,
        })
    }

    pub fn list(&self) -> Vec<Found> {
        let mut v: Vec<Found> = self.found.lock().unwrap().values().cloned().collect();
        v.sort_by(|a, b| a.host.cmp(&b.host).then(a.port.cmp(&b.port)));
        v
    }

    pub fn state(&self) -> Value {
        json!({ "found": self.list(), "scanning": self.scanning.load(Ordering::Relaxed) })
    }

    fn publish(&self) {
        self.emit.emit("discovery", self.state());
    }

    fn add(&self, f: Found) {
        let mut found = self.found.lock().unwrap();
        // This computer can answer on several interfaces (Wi-Fi + Ethernet):
        // list it once, under whichever of its addresses was seen first.
        let own = own_addresses();
        let host = if own.contains(&f.host) {
            found
                .keys()
                .find(|(k, h)| *k == f.kind && own.contains(h))
                .map(|(_, h)| h.clone())
                .unwrap_or_else(|| f.host.clone())
        } else {
            f.host.clone()
        };
        let key = (f.kind, host.clone());
        // Prefer the Bonjour name over a generic probe name.
        if let Some(existing) = found.get(&key)
            && existing.via == "bonjour"
            && f.via != "bonjour"
        {
            return;
        }
        found.insert(key, Found { host, ..f });
        drop(found);
        self.publish();
    }

    /// Stop any scan in progress and refuse new ones (used when switching modes).
    pub fn stop(&self) {
        self.stopped.store(true, Ordering::Relaxed);
    }

    /// Listen for QLab's Bonjour announcements until `until` (or a stop).
    fn run_mdns(&self, until: std::time::Instant) {
        let daemon = match mdns_sd::ServiceDaemon::new() {
            Ok(d) => d,
            Err(e) => {
                log::warn!("Bonjour unavailable: {e}");
                return;
            }
        };
        if !self.networks.is_empty() {
            // Only listen for Bonjour on interfaces inside the allowed networks.
            let _ = daemon.disable_interface(mdns_sd::IfKind::All);
            for ip in local_ipv4s() {
                if self.networks.iter().any(|n| n.contains(ip)) {
                    let _ = daemon.enable_interface(mdns_sd::IfKind::Addr(IpAddr::V4(ip)));
                }
            }
        }
        let rx = match daemon.browse("_qlab._tcp.local.") {
            Ok(rx) => rx,
            Err(e) => {
                log::warn!("Bonjour browse failed: {e}");
                return;
            }
        };
        loop {
            if self.stopped.load(Ordering::Relaxed) || std::time::Instant::now() >= until {
                let _ = daemon.shutdown();
                return;
            }
            let event = match rx.recv_timeout(Duration::from_millis(500)) {
                Ok(e) => e,
                Err(mdns_sd::RecvTimeoutError::Timeout) => continue,
                Err(mdns_sd::RecvTimeoutError::Disconnected) => return,
            };
            match event {
                mdns_sd::ServiceEvent::ServiceResolved(info) => {
                    let mut addrs: Vec<Ipv4Addr> = info.get_addresses_v4().into_iter().collect();
                    // Prefer routable addresses over link-local ones.
                    addrs.sort_by_key(|a| (a.is_link_local(), *a));
                    addrs.retain(|a| self.networks.is_empty() || self.networks.iter().any(|n| n.contains(*a)));
                    let Some(ip) = addrs.first() else { continue };
                    let name = info
                        .get_fullname()
                        .split("._qlab")
                        .next()
                        .unwrap_or("QLab")
                        .replace("\\032", " ")
                        .to_string();
                    let key = (DeviceKind::Qlab, ip.to_string());
                    self.mdns_names.lock().unwrap().insert(info.get_fullname().to_string(), key);
                    self.add(Found {
                        kind: DeviceKind::Qlab,
                        name,
                        host: ip.to_string(),
                        port: info.get_port(),
                        via: "bonjour",
                    });
                }
                mdns_sd::ServiceEvent::ServiceRemoved(_, fullname) => {
                    if let Some(key) = self.mdns_names.lock().unwrap().remove(&fullname) {
                        self.found.lock().unwrap().remove(&key);
                        self.publish();
                    }
                }
                _ => {}
            }
        }
    }

    /// Scan once: Bonjour and a sweep of all local subnets, side by side.
    /// Calls while a scan is running are ignored.
    pub async fn scan(self: Arc<Self>) {
        if !self.enabled || self.stopped.load(Ordering::Relaxed) || self.scanning.swap(true, Ordering::SeqCst) {
            return;
        }
        self.publish();
        let me = self.clone();
        let until = std::time::Instant::now() + BONJOUR_FOR;
        let bonjour = tokio::task::spawn_blocking(move || me.run_mdns(until));
        let targets = sweep_targets(&self.networks);
        log::info!("discovery: probing {} addresses", targets.len());
        let me = self.clone();
        futures::stream::iter(targets.into_iter().flat_map(|ip| {
            [(ip, DeviceKind::Qlab), (ip, DeviceKind::Eos)]
        }))
        .for_each_concurrent(CONCURRENCY, |(ip, kind)| {
            let me = me.clone();
            async move {
                if let Some(name) = probe(ip, kind).await {
                    me.add(Found { kind, name, host: ip.to_string(), port: kind.default_port(), via: "scan" });
                }
            }
        })
        .await;
        for (ip, show) in theatremix_sweep(&sweep_targets(&self.networks)).await {
            let name = if show.is_empty() { "TheatreMix".to_string() } else { format!("TheatreMix · {show}") };
            let port = DeviceKind::Theatremix.default_port();
            self.add(Found { kind: DeviceKind::Theatremix, name, host: ip.to_string(), port, via: "scan" });
        }
        let _ = bonjour.await;
        self.scanning.store(false, Ordering::SeqCst);
        self.publish();
    }
}

/// TheatreMix answers OSC over UDP only: ask every address at once from one
/// socket and collect who replies. Returns (address, show name).
pub async fn theatremix_sweep(targets: &[Ipv4Addr]) -> Vec<(Ipv4Addr, String)> {
    let Ok(sock) = tokio::net::UdpSocket::bind(("0.0.0.0", 0)).await else { return vec![] };
    let Ok(hello) = rosc::encoder::encode(&rosc::OscPacket::Message(crate::tmix::hello())) else { return vec![] };
    let port = DeviceKind::Theatremix.default_port();
    for ip in targets {
        let _ = sock.send_to(&hello, (*ip, port)).await;
    }
    let mut found = Vec::new();
    let mut buf = [0u8; 2048];
    let deadline = tokio::time::Instant::now() + REPLY_TIMEOUT;
    while let Ok(Ok((n, from))) = tokio::time::timeout_at(deadline, sock.recv_from(&mut buf)).await {
        let (IpAddr::V4(ip), true) = (from.ip(), from.port() == port) else { continue };
        let Ok((_, packet)) = rosc::decoder::decode_udp(&buf[..n]) else { continue };
        let mut msgs = Vec::new();
        crate::osc::flatten(packet, &mut msgs);
        if let Some((_, show)) = msgs.iter().find_map(crate::tmix::hello_reply)
            && !found.iter().any(|(f, _)| *f == ip)
        {
            found.push((ip, show));
        }
    }
    found
}

/// IPv4 addresses of this computer.
fn own_addresses() -> HashSet<String> {
    if_addrs::get_if_addrs()
        .unwrap_or_default()
        .into_iter()
        .filter_map(|i| match i.addr {
            if_addrs::IfAddr::V4(v4) => Some(v4.ip.to_string()),
            _ => None,
        })
        .collect()
}

/// This computer's IPv4 addresses (excluding loopback).
fn local_ipv4s() -> Vec<Ipv4Addr> {
    if_addrs::get_if_addrs()
        .unwrap_or_default()
        .into_iter()
        .filter_map(|i| match i.addr {
            if_addrs::IfAddr::V4(v4) if !v4.ip.is_loopback() => Some(v4.ip),
            _ => None,
        })
        .collect()
}

/// Every host address on each active IPv4 interface (capped per interface),
/// limited to `networks` when that is non-empty.
pub fn sweep_targets(networks: &[Net]) -> Vec<Ipv4Addr> {
    let mut out = HashSet::new();
    let ifaces = if_addrs::get_if_addrs().unwrap_or_default();
    let mut any_external = false;
    for iface in ifaces {
        let if_addrs::IfAddr::V4(v4) = &iface.addr else { continue };
        // Skip loopback, down interfaces and point-to-point links (VPN tunnels).
        if v4.ip.is_loopback() || !iface.is_oper_up() || iface.is_p2p() {
            continue;
        }
        any_external = true;
        out.extend(
            hosts_in(v4.ip, v4.prefixlen)
                .into_iter()
                .filter(|h| networks.is_empty() || networks.iter().any(|n| n.contains(*h))),
        );
    }
    if !any_external && networks.is_empty() {
        out.insert(Ipv4Addr::LOCALHOST);
    }
    let mut v: Vec<Ipv4Addr> = out.into_iter().collect();
    v.sort();
    v
}

pub fn hosts_in(ip: Ipv4Addr, prefix: u8) -> Vec<Ipv4Addr> {
    let prefix = prefix.clamp(MAX_PREFIX_SWEEP, 32);
    if prefix >= 31 {
        return vec![ip];
    }
    let mask = u32::MAX << (32 - prefix);
    let net = u32::from(ip) & mask;
    let bcast = net | !mask;
    (net + 1..bcast).map(Ipv4Addr::from).collect()
}

/// Speak just enough protocol to confirm a device. Returns its name.
pub async fn probe(ip: Ipv4Addr, kind: DeviceKind) -> Option<String> {
    let addr = SocketAddr::new(IpAddr::V4(ip), kind.default_port());
    let mut s = tokio::time::timeout(CONNECT_TIMEOUT, TcpStream::connect(addr)).await.ok()?.ok()?;
    let hello = match kind {
        DeviceKind::Qlab => msg("/workspaces", vec![]),
        DeviceKind::Eos => msg("/eos/ping", vec![]),
        DeviceKind::Theatremix => return None, // UDP: see theatremix_sweep
        DeviceKind::Music => return None,      // on this computer, never found on the network
    };
    s.write_all(&slip_encode(&hello)).await.ok()?;
    let mut dec = SlipDecoder::default();
    let mut buf = [0u8; 8192];
    let deadline = tokio::time::Instant::now() + REPLY_TIMEOUT;
    loop {
        let n = tokio::time::timeout_at(deadline, s.read(&mut buf)).await.ok()?.ok()?;
        if n == 0 {
            return None;
        }
        for m in dec.feed(&buf[..n]) {
            match kind {
                DeviceKind::Qlab if m.addr == "/reply/workspaces" => {
                    let names: Vec<String> = arg_str(&m, 0)
                        .and_then(|s| serde_json::from_str::<Value>(s).ok())
                        .and_then(|v| v.get("data").cloned())
                        .and_then(|d| d.as_array().cloned())
                        .unwrap_or_default()
                        .iter()
                        .filter_map(|w| w.get("displayName")?.as_str().map(str::to_string))
                        .collect();
                    return Some(if names.len() == 1 { names[0].clone() } else { "QLab".into() });
                }
                DeviceKind::Eos if m.addr.starts_with("/eos/out") => return Some("ETC Eos".into()),
                _ => {}
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn subnet_hosts() {
        let h = hosts_in(Ipv4Addr::new(192, 168, 1, 50), 24);
        assert_eq!(h.len(), 254);
        assert_eq!(h[0], Ipv4Addr::new(192, 168, 1, 1));
        assert_eq!(*h.last().unwrap(), Ipv4Addr::new(192, 168, 1, 254));
        // 10.101.0.0/16 (ETC default) is capped to the /20 around us
        let h = hosts_in(Ipv4Addr::new(10, 101, 100, 7), 16);
        assert_eq!(h.len(), 4094);
        assert!(h.contains(&Ipv4Addr::new(10, 101, 100, 101)));
    }
}
