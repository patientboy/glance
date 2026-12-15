//! Wake-on-LAN across a tailnet.
//!
//! A magic packet is a LAN broadcast, so it can't cross Tailscale. Instead, a computer that
//! is on the same network as the sleeping machine and is running Glance acts as a **relay**:
//! it listens on its Tailscale address (port 5959) and broadcasts the packet on its LAN.
//!
//! The relay also learns MAC addresses by itself: every couple of minutes it matches the
//! LAN addresses Tailscale reports for online peers against its ARP table, so it can still
//! wake a machine after that machine has gone to sleep.

use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr};
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::{TcpListener, TcpStream, UdpSocket};
use tokio::task::AbortHandle;

use crate::tailscale;

pub const RELAY_PORT: u16 = 5959;

#[derive(Default)]
struct Learned {
    /// Tailscale IP → MAC.
    macs: HashMap<String, String>,
    /// Tailscale IP → LAN IPv4s, for aiming the broadcast.
    lans: HashMap<String, Vec<Ipv4Addr>>,
    file: Option<PathBuf>,
}

fn learned() -> &'static Mutex<Learned> {
    static L: OnceLock<Mutex<Learned>> = OnceLock::new();
    L.get_or_init(Default::default)
}

pub fn set_store(path: PathBuf) {
    let mut l = learned().lock().unwrap();
    if let Ok(s) = std::fs::read_to_string(&path) {
        if let Ok(m) = serde_json::from_str(&s) {
            l.macs = m;
        }
    }
    l.file = Some(path);
}

fn save(l: &Learned) {
    if let Some(f) = &l.file {
        if let Some(dir) = f.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let _ = std::fs::write(f, serde_json::to_string_pretty(&l.macs).unwrap_or_default());
    }
}

pub fn parse_mac(s: &str) -> Option<[u8; 6]> {
    let parts: Vec<&str> = s.trim().split(|c| c == ':' || c == '-' || c == '.').filter(|p| !p.is_empty()).collect();
    let hex: String = if parts.len() == 6 {
        parts.iter().map(|p| format!("{:0>2}", p)).collect()
    } else {
        s.chars().filter(|c| c.is_ascii_hexdigit()).collect()
    };
    if hex.len() != 12 {
        return None;
    }
    let mut mac = [0u8; 6];
    for (i, b) in mac.iter_mut().enumerate() {
        *b = u8::from_str_radix(&hex[i * 2..i * 2 + 2], 16).ok()?;
    }
    if mac == [0; 6] || mac == [0xff; 6] {
        return None;
    }
    Some(mac)
}

pub fn format_mac(m: &[u8; 6]) -> String {
    m.iter().map(|b| format!("{b:02X}")).collect::<Vec<_>>().join(":")
}

fn magic_packet(mac: &[u8; 6]) -> Vec<u8> {
    let mut p = vec![0xff; 6];
    for _ in 0..16 {
        p.extend_from_slice(mac);
    }
    p
}

/// Broadcasts the magic packet on this machine's networks (and aimed at the target's
/// subnet, when known), on both usual ports, a few times.
pub async fn broadcast(mac: &[u8; 6], lan_hints: &[Ipv4Addr]) -> Result<(), String> {
    let sock = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).await.map_err(|e| e.to_string())?;
    sock.set_broadcast(true).map_err(|e| e.to_string())?;
    let packet = magic_packet(mac);
    let mut targets = vec![Ipv4Addr::BROADCAST];
    for ip in lan_hints {
        let o = ip.octets();
        targets.push(Ipv4Addr::new(o[0], o[1], o[2], 255)); // assume a /24, the common home LAN
    }
    let mut sent = false;
    for _ in 0..3 {
        for t in &targets {
            for port in [9u16, 7] {
                sent |= sock.send_to(&packet, (*t, port)).await.is_ok();
            }
        }
        tokio::time::sleep(Duration::from_millis(150)).await;
    }
    if sent {
        Ok(())
    } else {
        Err("Couldn't send the wake packet on this network".into())
    }
}

/// Reads the OS ARP / neighbour table as (IPv4, MAC) pairs.
async fn arp_table() -> Vec<(Ipv4Addr, [u8; 6])> {
    let out = if cfg!(windows) {
        tailscale::run("arp", &["-a"]).await
    } else if cfg!(target_os = "linux") {
        tailscale::run("ip", &["neigh"]).await
    } else {
        tailscale::run("arp", &["-an"]).await
    };
    let Ok(text) = out else { return vec![] };
    text.lines()
        .filter_map(|line| {
            let mut ip = None;
            let mut mac = None;
            for tok in line.split_whitespace() {
                let t = tok.trim_matches(|c| c == '(' || c == ')');
                if ip.is_none() {
                    ip = t.parse::<Ipv4Addr>().ok();
                }
                if mac.is_none() && (t.matches(':').count() == 5 || t.matches('-').count() == 5) {
                    mac = parse_mac(t);
                }
            }
            Some((ip?, mac?))
        })
        .collect()
}

/// Matches online peers' LAN addresses to the ARP table and remembers their MACs.
pub async fn learn() {
    let peers = tailscale::lan_addresses().await;
    if peers.is_empty() {
        return;
    }
    let arp = arp_table().await;
    let mut l = learned().lock().unwrap();
    let mut changed = false;
    for (ts_ip, lans) in peers {
        if lans.is_empty() {
            continue;
        }
        if let Some((_, mac)) = arp.iter().find(|(ip, _)| lans.contains(ip)) {
            let m = format_mac(mac);
            if l.macs.get(&ts_ip) != Some(&m) {
                l.macs.insert(ts_ip.clone(), m);
                changed = true;
            }
        }
        l.lans.insert(ts_ip, lans);
    }
    if changed {
        save(&l);
    }
}

#[derive(Deserialize)]
struct WakeRequest {
    /// The sleeping machine's Tailscale IP (used to look up its MAC).
    ip: Option<String>,
    mac: Option<String>,
}

#[derive(Serialize, Deserialize)]
pub struct WakeReply {
    pub ok: bool,
    #[serde(default)]
    pub mac: Option<String>,
    #[serde(default)]
    pub error: Option<String>,
}

/// Wakes a machine from this computer: uses the given MAC, or one learned earlier.
pub async fn wake_here(ip: Option<&str>, mac: Option<&str>) -> WakeReply {
    let known = |ip: Option<&str>| {
        let l = learned().lock().unwrap();
        let ip = ip?;
        Some((l.macs.get(ip).cloned(), l.lans.get(ip).cloned().unwrap_or_default()))
    };
    let (mut learned_mac, mut lans) = known(ip).unwrap_or_default();
    if mac.is_none() && learned_mac.is_none() {
        learn().await;
        (learned_mac, lans) = known(ip).unwrap_or_default();
    }
    let Some(m) = mac.and_then(parse_mac).or_else(|| learned_mac.as_deref().and_then(parse_mac)) else {
        return WakeReply {
            ok: false,
            mac: None,
            error: Some(
                "No MAC address known for that machine yet. Add it in the machine's settings, \
                 or wait until the relay has seen it online."
                    .into(),
            ),
        };
    };
    match broadcast(&m, &lans).await {
        Ok(()) => WakeReply { ok: true, mac: Some(format_mac(&m)), error: None },
        Err(e) => WakeReply { ok: false, mac: Some(format_mac(&m)), error: Some(e) },
    }
}

/// Asks a relay (another computer running Glance) to wake a machine.
pub async fn wake_via(relay: &str, ip: Option<&str>, mac: Option<&str>) -> WakeReply {
    let fail = |e: String| WakeReply { ok: false, mac: None, error: Some(e) };
    let conn = tokio::time::timeout(Duration::from_secs(6), TcpStream::connect((relay, RELAY_PORT))).await;
    let mut s = match conn {
        Ok(Ok(s)) => s,
        _ => {
            return fail(format!(
                "Couldn't reach the wake relay {relay}. Is Glance open there with \"Wake relay\" turned on?"
            ))
        }
    };
    let req = serde_json::json!({ "ip": ip, "mac": mac }).to_string() + "\n";
    if s.write_all(req.as_bytes()).await.is_err() {
        return fail("The wake relay closed the connection".into());
    }
    let mut line = String::new();
    let read = tokio::time::timeout(Duration::from_secs(15), BufReader::new(s).read_line(&mut line)).await;
    match read {
        Ok(Ok(_)) => serde_json::from_str(&line).unwrap_or_else(|_| fail("The wake relay sent an unexpected reply".into())),
        _ => fail("The wake relay didn't answer".into()),
    }
}

pub(crate) fn from_tailnet(ip: IpAddr) -> bool {
    match ip {
        // 100.64.0.0/10 (Tailscale's CGNAT range)
        IpAddr::V4(v4) => v4.octets()[0] == 100 && (v4.octets()[1] & 0xc0) == 64,
        IpAddr::V6(v6) => v6.segments()[..3] == [0xfd7a, 0x115c, 0xa1e0],
    }
}

/// Starts the relay on this machine's Tailscale address. Abort the handle to stop it.
pub async fn start_relay() -> Result<(Vec<AbortHandle>, Ipv4Addr), String> {
    let ip = tailscale::self_ip().await?;
    let listener = TcpListener::bind((ip, RELAY_PORT))
        .await
        .map_err(|e| format!("Couldn't listen on {ip}:{RELAY_PORT}: {e}"))?;
    let server = tokio::spawn(async move {
        loop {
            let Ok((stream, peer)) = listener.accept().await else { continue };
            if !from_tailnet(peer.ip()) {
                continue;
            }
            tokio::spawn(async move {
                let (r, mut w) = stream.into_split();
                let mut line = String::new();
                let mut r = BufReader::new(r).take(4096);
                if tokio::time::timeout(Duration::from_secs(5), r.read_line(&mut line)).await.is_err() {
                    return;
                }
                let reply = match serde_json::from_str::<WakeRequest>(&line) {
                    Ok(req) => wake_here(req.ip.as_deref(), req.mac.as_deref()).await,
                    Err(_) => WakeReply { ok: false, mac: None, error: Some("Bad request".into()) },
                };
                let _ = w.write_all((serde_json::to_string(&reply).unwrap_or_default() + "\n").as_bytes()).await;
            });
        }
    });
    let learner = tokio::spawn(async {
        loop {
            learn().await;
            tokio::time::sleep(Duration::from_secs(120)).await;
        }
    });
    Ok((vec![server.abort_handle(), learner.abort_handle()], ip))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn macs() {
        assert_eq!(parse_mac("aa-bb-cc-dd-ee-ff"), Some([0xaa, 0xbb, 0xcc, 0xdd, 0xee, 0xff]));
        assert_eq!(parse_mac("0:1c:42:a:b:c"), Some([0, 0x1c, 0x42, 0x0a, 0x0b, 0x0c]));
        assert_eq!(parse_mac("001C.42AB.CDEF"), Some([0, 0x1c, 0x42, 0xab, 0xcd, 0xef]));
        assert_eq!(parse_mac("ff:ff:ff:ff:ff:ff"), None);
        assert_eq!(magic_packet(&[1, 2, 3, 4, 5, 6]).len(), 102);
        assert!(from_tailnet("100.90.52.93".parse().unwrap()));
        assert!(!from_tailnet("192.168.1.5".parse().unwrap()));
    }
}
