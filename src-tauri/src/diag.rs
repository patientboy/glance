//! Connection check (WI-004, ADR-004): which step of a connection fails, and what to do.
//!
//! Nine stages for one host and port, decided from exactly three bounded sources: one
//! `tailscale status --json` from a fixed path (S1-S4), one name lookup and one TCP connection to
//! the first address (S5, and S2 from that socket), and the server's hello and security types on
//! that socket (S6, S7; `rfb::probe`). S8 adds the remembered identity (`trust::pinned`, read
//! only) and S8/S9 the original failure the page passes in.
//!
//! It can't send a credential: its input has none. It can't approve an identity: it only reads
//! the pin store. What it returns is typed: enums, numbers, a validated relay region and the
//! server's cleaned text (`ServerText`). Names, the tailnet's name and addresses are used inside a
//! run for matching and cleaning (`Known`) and never leave it. Nothing here is logged or stored.

use std::fmt::Write as _;
use std::future::Future;
use std::io;
use std::net::{IpAddr, SocketAddr};
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde::Serialize;
use tokio::sync::{oneshot, OwnedSemaphorePermit, Semaphore};

use crate::rfb::probe::{self, End};
use crate::rfb::{trust, BoxR, BoxW, FailKind};
use crate::tailscale::CliOutcome;

// ───────────── Limits ─────────────

#[derive(Clone, Copy, Debug)]
pub struct Limits {
    /// The CLI call (S1-S4).
    pub cli: Duration,
    /// The name lookup (part of S5).
    pub lookup: Duration,
    /// The TCP connection (S5).
    pub connect: Duration,
    /// Hello, types and close (S6, S7).
    pub probe: probe::Limits,
    /// The whole run; stages still open then read "took too long".
    pub whole: Duration,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            cli: Duration::from_secs(5),
            lookup: Duration::from_secs(3),
            connect: Duration::from_secs(7),
            probe: probe::Limits::default(),
            whole: Duration::from_secs(20),
        }
    }
}

/// Live runs in the app, resolver threads included (SEC-8).
pub const MAX_RUNS: usize = 4;

// ───────────── What the page gets ─────────────

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Outcome {
    Running,
    Passed,
    Failed,
    CantCheck,
    NotChecked,
    Info,
}

/// What a stage saw. The page words each one (`src/diagnose.ts`); the export prints the name.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Code {
    Checking,
    NotChecked,
    TookTooLong,
    // S1 (and S2-S4 when Tailscale can't be asked)
    Running,
    Stopped,
    NeedsLogin,
    NeedsApproval,
    Starting,
    NoCli,
    CliError,
    Device,
    NotTailnetTarget,
    // S2
    Carried,
    NotCarried,
    Unknown,
    // S3
    Online,
    Offline,
    KeyExpired,
    NotAPeer,
    Missing,
    // S4
    Direct,
    Relayed,
    // S5
    Open,
    Unresolved,
    Refused,
    TimedOut,
    NoRoute,
    Other,
    // S6
    Rfb,
    NotVnc,
    ClosedBeforeHello,
    Protocol,
    // S7
    Offers,
    NoneSupported,
    Closed,
    // S8
    Remembered,
    NotRemembered,
    CannotProve,
    Untrusted,
    Downgrade,
    Tampered,
    // S9
    NotTested,
    LoginFailed,
    Slow,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum AddrClass {
    Tailscale,
    Private,
    Public,
}

impl AddrClass {
    pub fn of(ip: IpAddr) -> Self {
        let ip = ip.to_canonical();
        if trust::is_tailnet(ip) {
            return Self::Tailscale;
        }
        let private = match ip {
            IpAddr::V4(v4) => v4.is_private() || v4.is_loopback() || v4.is_link_local() || v4.is_unspecified(),
            IpAddr::V6(v6) => {
                let s = v6.segments()[0];
                v6.is_loopback() || v6.is_unspecified() || (s & 0xfe00) == 0xfc00 || (s & 0xffc0) == 0xfe80
            }
        };
        if private {
            Self::Private
        } else {
            Self::Public
        }
    }
    fn words(self) -> &'static str {
        match self {
            Self::Tailscale => "Tailscale address",
            Self::Private => "private address",
            Self::Public => "public address",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum NameKind {
    Address,
    MagicDns,
    Other,
}

/// A DERP region code as Tailscale reports it, kept only if it is `[a-z0-9]{1,8}` (Q3).
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(transparent)]
pub struct Region(String);

impl Region {
    pub fn parse(s: &str) -> Option<Self> {
        let ok = (1..=8).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit());
        ok.then(|| Self(s.to_string()))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct Rfb {
    pub major: u32,
    pub minor: u32,
}

/// The only evidence values that cross to the page. Each is typed; `reason` is cleaned.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Data {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub port: Option<u16>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rfb: Option<Rfb>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub types: Option<Vec<u32>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pinned: Option<trust::Kind>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub relay: Option<Region>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub addr: Option<AddrClass>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub io: Option<&'static str>,
    /// Shown on screen only (as text); never in the export (owner's decision).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<ServerText>,
}

impl Data {
    fn is_empty(&self) -> bool {
        *self == Self::default()
    }
}

/// One stage's result, sent to the page as it is decided.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StageEvent {
    pub stage: u8,
    pub result: Outcome,
    pub code: Code,
    /// Taken from the original failure rather than seen by this check ("When you connected:").
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub earlier: bool,
    #[serde(skip_serializing_if = "Data::is_empty")]
    pub data: Data,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct Earlier {
    pub kind: FailKind,
    /// The stage the original failure belongs to (FR-4); none for a lost session.
    pub stage: Option<u8>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TargetInfo {
    pub addr: Option<AddrClass>,
    pub name: NameKind,
    pub port: u16,
    pub username_set: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Report {
    pub stages: Vec<StageEvent>,
    pub earlier: Option<Earlier>,
    pub target: TargetInfo,
    /// "Copy details": rendered here from the fields above, Glance's own words only.
    pub export: String,
}

#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct DiagError {
    pub code: &'static str,
}

impl DiagError {
    fn invalid() -> Self {
        Self { code: "invalid" }
    }
    fn busy() -> Self {
        Self { code: "busy" }
    }
    fn cancelled() -> Self {
        Self { code: "cancelled" }
    }
}

// ───────────── Input ─────────────

/// What the page asks for. No username or password field exists (NFR-1): only whether a
/// username is set. `host` is the only text.
#[derive(Debug, Clone)]
pub struct Ask {
    pub run: u32,
    pub host: String,
    pub port: u16,
    pub username_set: bool,
    /// The failure the page saw; it only changes wording, never trust.
    pub prior: Option<FailKind>,
}

impl Ask {
    /// Host trimmed, 1-255 bytes, no control characters or whitespace; port 1-65535 (NFR-4).
    fn validated(mut self) -> Result<Self, DiagError> {
        let host = self.host.trim();
        if host.is_empty() || host.len() > 255 || host.chars().any(|c| c.is_control() || c.is_whitespace()) || self.port == 0 {
            return Err(DiagError::invalid());
        }
        self.host = host.to_string();
        Ok(self)
    }
}

/// Where the export's header comes from.
#[derive(Debug, Clone)]
pub struct Meta {
    pub version: String,
    pub os: &'static str,
    pub mobile: bool,
    /// Seconds since 1970 (UTC).
    pub now: u64,
}

impl Meta {
    pub fn now(version: &str) -> Self {
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
        Self { version: version.to_string(), os: std::env::consts::OS, mobile: cfg!(any(target_os = "android", target_os = "ios")), now }
    }
}

// ───────────── The three sources, behind a trait so tests fake each ─────────────

pub type BoxFut<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;
/// One of the `MAX_RUNS` places. A run holds it, and so does its resolver thread, which can
/// outlive a cancelled run (F-7).
pub type Slot = Arc<OwnedSemaphorePermit>;

/// A run's place and its "resolver still running" token. The registry keeps a clone of the token;
/// the run hands its own to the resolver, so a count above one means a lookup is (or may soon be)
/// running on this place.
pub struct Place {
    pub slot: Slot,
    pub resolving: Arc<()>,
}

impl Place {
    pub fn new(slot: Slot) -> Self {
        Self { slot, resolving: Arc::new(()) }
    }
}

/// What a resolver thread holds until the OS returns: the run's place and its token.
pub struct Hold {
    _slot: Slot,
    _resolving: Arc<()>,
}

pub struct Conn {
    pub r: BoxR,
    pub w: BoxW,
    pub peer: SocketAddr,
    pub local: SocketAddr,
}

pub trait DiagEnv: Send + Sync {
    fn mobile(&self) -> bool;
    fn status(&self, limit: Duration) -> BoxFut<'_, CliOutcome>;
    fn lookup(&self, host: String, port: u16, hold: Hold) -> BoxFut<'_, io::Result<Vec<SocketAddr>>>;
    fn connect(&self, addr: SocketAddr) -> BoxFut<'_, io::Result<Conn>>;
}

/// The real sources.
pub struct RealEnv;

impl DiagEnv for RealEnv {
    fn mobile(&self) -> bool {
        cfg!(any(target_os = "android", target_os = "ios"))
    }
    fn status(&self, limit: Duration) -> BoxFut<'_, CliOutcome> {
        Box::pin(crate::tailscale::status_full(limit))
    }
    fn lookup(&self, host: String, port: u16, hold: Hold) -> BoxFut<'_, io::Result<Vec<SocketAddr>>> {
        Box::pin(async move {
            // Our own blocking thread, holding the run's place until the OS resolver returns.
            let job = tokio::task::spawn_blocking(move || {
                let _hold = hold;
                std::net::ToSocketAddrs::to_socket_addrs(&(host.as_str(), port)).map(|a| a.collect::<Vec<_>>())
            });
            job.await.map_err(|_| io::Error::other("lookup"))?
        })
    }
    fn connect(&self, addr: SocketAddr) -> BoxFut<'_, io::Result<Conn>> {
        Box::pin(async move {
            let s = tokio::net::TcpStream::connect(addr).await?;
            let _ = s.set_nodelay(true);
            let (peer, local) = (s.peer_addr()?, s.local_addr()?);
            let (r, w) = s.into_split();
            Ok(Conn { r: Box::new(r), w: Box::new(w), peer, local })
        })
    }
}

// ───────────── Tailscale status ─────────────

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Backend {
    Running,
    Stopped,
    NeedsLogin,
    NeedsMachineAuth,
    Other,
}

/// One peer, as the check keeps it: no name, no endpoint address.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PeerFacts {
    pub ips: Vec<IpAddr>,
    pub online: Option<bool>,
    pub expired: bool,
    /// `CurAddr` non-empty (its value is dropped at parse).
    pub direct: bool,
    /// Active (recent traffic) with no `CurAddr` but a `Relay`: going through DERP. An idle peer
    /// has a home `Relay` too, so it is not "relayed" (R-5); its region is still kept.
    pub relayed: bool,
    pub region: Option<Region>,
}

/// What `parse_status` keeps. Names stay in `Known` and `names` (matching only).
#[derive(Debug)]
pub struct DiagStatus {
    pub backend: Backend,
    pub self_status: trust::SelfStatus,
    pub peers: Vec<(PeerFacts, Vec<String>)>,
    pub suffix: Option<String>,
}

/// Parses full `tailscale status --json`. `None` when it isn't what Glance expects. Every name it
/// sees goes into `known`, for cleaning server text.
pub fn parse_status(json: &str, known: &mut Known) -> Option<DiagStatus> {
    let v: serde_json::Value = serde_json::from_str(json).ok()?;
    let backend = match v.get("BackendState")?.as_str()? {
        "Running" => Backend::Running,
        "Stopped" => Backend::Stopped,
        "NeedsLogin" => Backend::NeedsLogin,
        "NeedsMachineAuth" => Backend::NeedsMachineAuth,
        _ => Backend::Other,
    };
    let ips = |x: &serde_json::Value| -> Vec<IpAddr> {
        x.as_array().into_iter().flatten().filter_map(|i| i.as_str()?.trim().parse().ok()).collect()
    };
    let me = &v["Self"];
    let self_status = trust::SelfStatus { running: backend == Backend::Running, ips: ips(&me["TailscaleIPs"]) };
    for n in [&me["DNSName"], &me["HostName"]] {
        known.add(n.as_str().unwrap_or(""), "this device");
    }
    let suffix = v["MagicDNSSuffix"].as_str().map(|s| s.trim_end_matches('.').to_string()).filter(|s| !s.is_empty());
    for n in [&v["MagicDNSSuffix"], &v["CurrentTailnet"]["Name"], &v["CurrentTailnet"]["MagicDNSSuffix"]] {
        known.add_whole(n.as_str().unwrap_or(""), "tailnet");
    }
    let mut peers = Vec::new();
    for p in v["Peer"].as_object().into_iter().flat_map(|m| m.values()) {
        let names: Vec<String> = [&p["DNSName"], &p["HostName"]]
            .iter()
            .filter_map(|n| n.as_str())
            .map(|n| n.trim().trim_end_matches('.').to_string())
            .filter(|n| !n.is_empty())
            .collect();
        let relay = p["Relay"].as_str().unwrap_or("");
        let facts = PeerFacts {
            ips: ips(&p["TailscaleIPs"]),
            online: p["Online"].as_bool(),
            expired: p["Expired"].as_bool() == Some(true),
            direct: p["CurAddr"].as_str().is_some_and(|s| !s.is_empty()),
            relayed: p["Active"].as_bool() == Some(true) && !relay.is_empty(),
            region: Region::parse(relay),
        };
        peers.push((facts, names));
    }
    Some(DiagStatus { backend, self_status, peers, suffix })
}

impl DiagStatus {
    /// The peer the check is about: the one holding the address it will connect to; if the name
    /// didn't resolve, one whose MagicDNS name or host name is the name asked for. Its names
    /// become "machine" in `known`; every other peer's, "another machine".
    fn find(&self, addr: Option<IpAddr>, host: &str, known: &mut Known) -> Option<PeerFacts> {
        let hit = self.peers.iter().position(|(p, names)| match addr {
            Some(a) => p.ips.iter().any(|ip| ip.to_canonical() == a.to_canonical()),
            None => names_match(names, host),
        });
        for (i, (_, names)) in self.peers.iter().enumerate() {
            for n in names {
                known.add(n, if Some(i) == hit { "machine" } else { "another machine" });
            }
        }
        hit.map(|i| self.peers[i].0.clone())
    }
}

/// A peer's MagicDNS name (full or short) or host name is the name asked for.
fn names_match(names: &[String], host: &str) -> bool {
    let host = host.trim().trim_end_matches('.');
    names.iter().any(|n| n.eq_ignore_ascii_case(host) || n.split('.').next().is_some_and(|l| l.eq_ignore_ascii_case(host)))
}

// ───────────── Evidence and evaluation (pure) ─────────────

/// What Tailscale said, as far as the check needs it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Ts {
    Device,
    NoCli,
    CliError,
    Status { backend: Backend, self_ips: bool, peer: Option<PeerFacts> },
}

/// Why S5 failed: from the step that failed and `io::ErrorKind`, never from message text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reach {
    Unresolved,
    Refused,
    TimedOut,
    NoRoute,
    Other(io::ErrorKind),
}

impl Reach {
    pub fn from_io(k: io::ErrorKind) -> Self {
        use io::ErrorKind as K;
        match k {
            K::ConnectionRefused => Self::Refused,
            K::TimedOut => Self::TimedOut,
            K::HostUnreachable | K::NetworkUnreachable => Self::NoRoute,
            k => Self::Other(k),
        }
    }
}

/// Everything a run has found so far. `None` is "not known yet".
#[derive(Clone, Debug, Default)]
pub struct Evidence {
    pub tailscale: Option<Ts>,
    /// After the lookup: the first address, or `None` when the name didn't resolve.
    pub target: Option<Option<IpAddr>>,
    pub carriage: Option<trust::Carriage>,
    pub reach: Option<Result<(), Reach>>,
    pub port: u16,
    pub probe: Option<probe::Probe>,
    pub reason: Option<ServerText>,
    pub pinned: Option<trust::Kind>,
    pub prior: Option<FailKind>,
    /// The run is over: anything still open took too long.
    pub over: bool,
}

const SUPPORTED: [u32; 6] = [1, 2, 5, 19, 30, 129];
const ENCRYPTED: [u32; 3] = [5, 19, 129];

/// The stage a `FailKind` belongs to (FR-4).
pub fn stage_of(kind: FailKind) -> Option<u8> {
    use FailKind::*;
    match kind {
        LoginFailed | NeedsLogin | LoginTimeout => Some(9),
        Untrusted | Downgrade | Tampered => Some(8),
        Refused => Some(7),
        Protocol => Some(6),
        Unreachable => Some(5),
        Other | Dropped | Closed | Silent | Unverified | Cancelled | NotResumable => None,
    }
}

fn io_name(k: io::ErrorKind) -> &'static str {
    use io::ErrorKind as K;
    match k {
        K::ConnectionReset => "ConnectionReset",
        K::ConnectionAborted => "ConnectionAborted",
        K::AddrNotAvailable => "AddrNotAvailable",
        K::AddrInUse => "AddrInUse",
        K::PermissionDenied => "PermissionDenied",
        K::NotConnected => "NotConnected",
        K::InvalidInput => "InvalidInput",
        K::NetworkDown => "NetworkDown",
        K::UnexpectedEof => "UnexpectedEof",
        K::Interrupted => "Interrupted",
        K::WouldBlock => "WouldBlock",
        K::Unsupported => "Unsupported",
        _ => "Other",
    }
}

fn st(stage: u8, result: Outcome, code: Code) -> StageEvent {
    StageEvent { stage, result, code, earlier: false, data: Data::default() }
}

fn with(mut e: StageEvent, f: impl FnOnce(&mut Data)) -> StageEvent {
    f(&mut e.data);
    e
}

fn earlier(mut e: StageEvent) -> StageEvent {
    e.earlier = true;
    e
}

/// The stages, from the evidence so far. Display order is S1-S9; a failed stage stops the
/// check, and stages it didn't reach read "not checked". S8 is never "passed" (SEC-5).
pub fn evaluate(e: &Evidence) -> [Option<StageEvent>; 9] {
    use Code as C;
    use Outcome as O;
    let mut s: [Option<StageEvent>; 9] = Default::default();
    let mut put = |x: StageEvent| {
        let i = x.stage as usize - 1;
        s[i] = Some(x);
    };
    let not_checked = |stage| st(stage, O::NotChecked, C::NotChecked);

    // S1-S4: Tailscale (the CLI and the lookup run together; both are needed here).
    let mut stop = false;
    let mut s2_from_socket = false;
    let (Some(ts), Some(target)) = (&e.tailscale, &e.target) else {
        return finish(s, e.over);
    };
    let class = target.map(AddrClass::of);
    if class.is_some_and(|c| c != AddrClass::Tailscale) {
        put(with(st(1, O::Info, C::NotTailnetTarget), |d| d.addr = class));
        for i in 2..=4 {
            put(st(i, O::NotChecked, C::NotTailnetTarget));
        }
    } else {
        match ts {
            Ts::Device | Ts::NoCli | Ts::CliError => {
                let code = match ts {
                    Ts::Device => C::Device,
                    Ts::NoCli => C::NoCli,
                    _ => C::CliError,
                };
                for i in 1..=4 {
                    put(st(i, O::CantCheck, code));
                }
            }
            Ts::Status { backend, self_ips, peer } => {
                let s1 = match backend {
                    Backend::Running => st(1, O::Passed, C::Running),
                    Backend::Stopped => st(1, O::Failed, C::Stopped),
                    Backend::NeedsLogin => st(1, O::Failed, C::NeedsLogin),
                    Backend::NeedsMachineAuth => st(1, O::Failed, C::NeedsApproval),
                    Backend::Other => st(1, O::CantCheck, C::Starting),
                };
                let (passed, failed) = (s1.result == O::Passed, s1.result == O::Failed);
                put(s1);
                if failed {
                    stop = true;
                    for i in 2..=4 {
                        put(not_checked(i));
                    }
                } else {
                    let s3 = match peer {
                        Some(p) if p.expired => st(3, O::Failed, C::KeyExpired),
                        Some(p) => match p.online {
                            Some(true) => st(3, O::Passed, C::Online),
                            Some(false) => st(3, O::Failed, C::Offline),
                            None => st(3, O::CantCheck, C::Missing),
                        },
                        None => st(3, O::Info, C::NotAPeer),
                    };
                    let s3_failed = s3.result == O::Failed;
                    put(s3);
                    put(match peer {
                        _ if s3_failed => not_checked(4),
                        Some(p) if p.direct => st(4, O::Info, C::Direct),
                        Some(p) if p.relayed => with(st(4, O::Info, C::Relayed), |d| d.relay = p.region.clone()),
                        Some(_) => st(4, O::Info, C::Unknown),
                        None => not_checked(4),
                    });
                    if s3_failed {
                        stop = true;
                        put(not_checked(2));
                    } else if !passed || !self_ips {
                        put(st(2, O::CantCheck, C::Unknown));
                    } else {
                        s2_from_socket = true;
                    }
                }
            }
        }
    }

    // S2 from the one socket (never from the address range alone).
    let mut s2_failed = false;
    if s2_from_socket {
        match (&e.carriage, &e.reach) {
            (Some(trust::Carriage::Confirmed), _) => put(st(2, O::Passed, C::Carried)),
            (Some(trust::Carriage::NotCarried), _) => {
                s2_failed = true;
                put(st(2, O::Failed, C::NotCarried));
            }
            (Some(trust::Carriage::Unknown), _) => put(st(2, O::CantCheck, C::Unknown)),
            (None, Some(Err(_))) => put(not_checked(2)),
            (None, _) => {}
        }
    }

    // S5: the name and the port.
    if stop {
        for i in 5..=9 {
            put(not_checked(i));
        }
        return finish(s, e.over);
    }
    let port = e.port;
    match &e.reach {
        None => return finish(s, e.over),
        Some(Ok(())) => put(with(st(5, O::Passed, C::Open), |d| (d.port, d.addr) = (Some(port), class))),
        Some(Err(r)) => {
            let (code, io) = match r {
                Reach::Unresolved => (C::Unresolved, None),
                Reach::Refused => (C::Refused, None),
                Reach::TimedOut => (C::TimedOut, None),
                Reach::NoRoute => (C::NoRoute, None),
                Reach::Other(k) => (C::Other, Some(io_name(*k))),
            };
            put(with(st(5, O::Failed, code), |d| (d.port, d.addr, d.io) = (Some(port), class, io)));
            stop = true;
        }
    }
    if stop || s2_failed {
        for i in 6..=9 {
            put(not_checked(i));
        }
        return finish(s, e.over);
    }

    // S6-S9: the server, from the probe; S8 and S9 also from the original failure.
    let Some(p) = &e.probe else { return finish(s, e.over) };
    let prior = e.prior;
    // What this run sees at S7 (used below, and to decide whether an earlier `protocol` is S6's).
    // A 3.3 server picks the type itself, and `connect` takes only 1 or 2 from it (R-6).
    let rfb33 = matches!(p.hello, Some((3, minor)) if minor < 7);
    let supported: &[u32] = if rfb33 { &[1, 2] } else { &SUPPORTED };
    let s7_fails_here = match &p.end {
        End::Types(t) => !t.iter().any(|x| supported.contains(x)),
        End::Refused(_) | End::Closed | End::NotVnc | End::ClosedBeforeHello => true,
        End::TimedOut => false,
    };
    let s6 = match (p.hello, &p.end) {
        (Some((major, minor)), _) => {
            let rfb = |d: &mut Data| d.rfb = Some(Rfb { major, minor });
            // `protocol` also covers login methods Glance can't use: S6 is blamed only when this
            // run found nothing wrong at S6 or S7 (R-4).
            if prior == Some(FailKind::Protocol) && !s7_fails_here {
                earlier(with(st(6, O::Failed, C::Protocol), rfb))
            } else {
                with(st(6, O::Passed, C::Rfb), rfb)
            }
        }
        (None, End::NotVnc) => st(6, O::Failed, C::NotVnc),
        (None, End::TimedOut) => st(6, O::CantCheck, C::TookTooLong),
        (None, _) => st(6, O::Failed, C::ClosedBeforeHello),
    };
    let (s6_failed, s6_open) = (s6.result == O::Failed, s6.result == O::CantCheck);
    put(s6);
    let mut types: Option<&Vec<u32>> = None;
    let s7 = if s6_failed {
        not_checked(7)
    } else if s6_open {
        st(7, O::CantCheck, C::TookTooLong)
    } else {
        match &p.end {
            End::Types(t) if t.iter().any(|x| supported.contains(x)) => {
                if prior == Some(FailKind::Refused) {
                    earlier(st(7, O::Failed, C::Refused))
                } else {
                    types = Some(t);
                    with(st(7, O::Passed, C::Offers), |d| d.types = Some(t.clone()))
                }
            }
            End::Types(t) => with(st(7, O::Failed, C::NoneSupported), |d| d.types = Some(t.clone())),
            End::Refused(_) => with(st(7, O::Failed, C::Refused), |d| d.reason = e.reason.clone()),
            End::TimedOut => st(7, O::CantCheck, C::TookTooLong),
            End::Closed | End::NotVnc | End::ClosedBeforeHello => st(7, O::Failed, C::Closed),
        }
    };
    let s7_failed = s7.result == O::Failed;
    put(s7);
    if s6_failed || s7_failed {
        put(not_checked(8));
        put(not_checked(9));
        return finish(s, e.over);
    }
    let prior8 = match prior {
        Some(FailKind::Untrusted) => Some(C::Untrusted),
        Some(FailKind::Downgrade) => Some(C::Downgrade),
        Some(FailKind::Tampered) => Some(C::Tampered),
        _ => None,
    };
    let s8 = match types {
        Some(t) => {
            let has = |set: &[u32]| t.iter().any(|x| set.contains(x));
            let matches = match e.pinned {
                Some(trust::Kind::Tls) => has(&[19]),
                Some(trust::Kind::Rsa) => has(&[5, 129]),
                None => false,
            };
            let pin = |d: &mut Data| d.pinned = e.pinned;
            if e.pinned.is_some() && !matches {
                with(st(8, O::Failed, C::Downgrade), |d| (d.pinned, d.types) = (e.pinned, Some(t.clone())))
            } else if let Some(c) = prior8 {
                earlier(with(st(8, O::Failed, c), pin))
            } else if e.pinned.is_some() {
                // A remembered identity: the check doesn't re-check it, so never "passed" (F-4).
                with(st(8, O::Info, C::Remembered), pin)
            } else if has(&ENCRYPTED) {
                st(8, O::Info, C::NotRemembered)
            } else {
                st(8, O::Info, C::CannotProve)
            }
        }
        None => match prior8 {
            Some(c) => earlier(st(8, O::Failed, c)),
            None => st(8, O::CantCheck, C::TookTooLong),
        },
    };
    let s8_failed = s8.result == O::Failed;
    put(s8);
    put(match prior {
        _ if s8_failed => not_checked(9),
        Some(FailKind::LoginFailed) => earlier(st(9, O::Failed, C::LoginFailed)),
        Some(FailKind::NeedsLogin) => earlier(st(9, O::Failed, C::NeedsLogin)),
        Some(FailKind::LoginTimeout) => earlier(st(9, O::Failed, C::Slow)),
        _ => st(9, O::Info, C::NotTested),
    });
    finish(s, e.over)
}

/// At the end of a run, anything still open took too long.
fn finish(mut s: [Option<StageEvent>; 9], over: bool) -> [Option<StageEvent>; 9] {
    if over {
        for (i, x) in s.iter_mut().enumerate() {
            if x.is_none() {
                *x = Some(st(i as u8 + 1, Outcome::CantCheck, Code::TookTooLong));
            }
        }
    }
    s
}

// ───────────── Cleaning the server's words (SEC-1) ─────────────

/// Names this run knows (the target, this device, the tailnet, its peers), with what replaces
/// each. Used to clean server text; never serialised, never sent anywhere.
#[derive(Default)]
pub struct Known {
    names: Vec<(String, &'static str)>,
}

impl Known {
    /// The name the person asked for.
    pub fn target(host: &str) -> Self {
        let mut k = Self::default();
        k.add(host, "machine");
        k
    }
    /// A name and its first label (a short MagicDNS name).
    pub fn add(&mut self, name: &str, word: &'static str) {
        let name = name.trim().trim_end_matches('.');
        if name.parse::<IpAddr>().is_ok() {
            return;
        }
        self.add_whole(name, word);
        if let Some((first, _)) = name.split_once('.') {
            self.add_whole(first, word);
        }
    }
    pub fn add_whole(&mut self, name: &str, word: &'static str) {
        let name = name.trim().trim_end_matches('.');
        // Too short to be told from ordinary words.
        if name.chars().count() < 3 || name.eq_ignore_ascii_case("localhost") {
            return;
        }
        if !self.names.iter().any(|(n, _)| n.eq_ignore_ascii_case(name)) {
            self.names.push((name.to_string(), word));
        }
    }
    fn replace(&self, text: &str) -> String {
        let mut names: Vec<&(String, &'static str)> = self.names.iter().collect();
        names.sort_by_key(|(n, _)| std::cmp::Reverse(n.chars().count()));
        let mut out = text.to_string();
        for (name, word) in names {
            out = replace_folded(&out, name, word, true);
        }
        out
    }
}

/// One lower-case char per char, so positions never shift (a full lower-casing can change the
/// length, and indices from it must never be used on the original).
fn fold(c: char) -> char {
    c.to_lowercase().next().unwrap_or(c)
}

/// Replaces every case-insensitive occurrence of `needle`; with `bounded`, only where it isn't
/// part of a longer word.
fn replace_folded(text: &str, needle: &str, repl: &str, bounded: bool) -> String {
    let t: Vec<char> = text.chars().collect();
    let tf: Vec<char> = t.iter().copied().map(fold).collect();
    let n: Vec<char> = needle.chars().map(fold).collect();
    if n.is_empty() || n.len() > t.len() {
        return text.to_string();
    }
    let word = |c: char| c.is_alphanumeric() || c == '-' || c == '_';
    let mut out = String::with_capacity(text.len());
    let mut i = 0;
    while i < t.len() {
        let end = i + n.len();
        let hit = end <= t.len()
            && tf[i..end] == n[..]
            && (!bounded || ((i == 0 || !word(t[i - 1])) && (end == t.len() || !word(t[end]))));
        if hit {
            out.push_str(repl);
            i = end;
        } else {
            out.push(t[i]);
            i += 1;
        }
    }
    out
}

/// Format characters that hide or reorder text: soft hyphen, Arabic letter mark, Mongolian vowel
/// separator, zero-width and direction marks, bidi embeddings and isolates, word joiner and
/// invisible operators, BOM, interlinear annotations, tag characters.
fn invisible(c: char) -> bool {
    matches!(c,
        '\u{00AD}' | '\u{061C}' | '\u{180E}' | '\u{200B}'..='\u{200F}' | '\u{202A}'..='\u{202E}'
        | '\u{2060}'..='\u{2064}' | '\u{2066}'..='\u{2069}' | '\u{FEFF}' | '\u{FFF9}'..='\u{FFFB}'
        | '\u{0600}'..='\u{0605}' | '\u{06DD}' | '\u{070F}' | '\u{08E2}' | '\u{110BD}' | '\u{110CD}'
        | '\u{13430}'..='\u{1343F}' | '\u{1BCA0}'..='\u{1BCA3}' | '\u{1D173}'..='\u{1D17A}'
        | '\u{E0000}'..='\u{E007F}')
}

fn collapse(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// An IP address starting at `i` (IPv4 dotted quad, or IPv6 with optional `[..]`, `%zone`),
/// with any `:port` or `/prefix` after it: its length in chars and the address.
fn address_at(t: &[char], i: usize) -> Option<(usize, IpAddr)> {
    if i > 0 && (t[i - 1].is_ascii_alphanumeric() || t[i - 1] == ':' || t[i - 1] == '.') {
        return None;
    }
    let bracket = t[i] == '[';
    let start = i + usize::from(bracket);
    let mut j = start;
    // The longest IPv6 text (with an IPv4 tail) is 45 chars.
    while j < t.len() && j - start < 46 && (t[j].is_ascii_hexdigit() || t[j] == ':' || t[j] == '.') {
        j += 1;
    }
    if !t[start..j].iter().any(|c| *c == ':' || *c == '.') {
        return None;
    }
    let (mut k, ip) = (start + 1..=j).rev().find_map(|end| {
        let cand: String = t[start..end].iter().collect();
        cand.parse::<IpAddr>().ok().map(|ip| (end, ip))
    })?;
    if k < t.len() && t[k] == '%' {
        k += 1;
        while k < t.len() && (t[k].is_ascii_alphanumeric() || matches!(t[k], '_' | '.' | '-')) {
            k += 1;
        }
    }
    if bracket && k < t.len() && t[k] == ']' {
        k += 1;
    }
    if k + 1 < t.len() && (t[k] == ':' || t[k] == '/') && t[k + 1].is_ascii_digit() {
        k += 1;
        while k < t.len() && t[k].is_ascii_digit() {
            k += 1;
        }
    }
    Some((k - i, ip))
}

fn replace_addresses(s: &str) -> String {
    let t: Vec<char> = s.chars().collect();
    let mut out = String::with_capacity(s.len());
    let mut i = 0;
    while i < t.len() {
        if let Some((len, ip)) = address_at(&t, i) {
            out.push_str(AddrClass::of(ip).words());
            i += len;
        } else {
            out.push(t[i]);
            i += 1;
        }
    }
    out
}

/// Any `x@y` and any DNS-like `label.label` run (with a letter in it) is "a name".
fn replace_name_runs(s: &str) -> String {
    let part = |c: char| c.is_alphanumeric() || matches!(c, '.' | '-' | '_' | '@' | '%' | '+');
    let mut out = String::with_capacity(s.len());
    let mut run = String::new();
    let flush = |run: &mut String, out: &mut String| {
        let core = run.trim_matches(|c| c == '.' || c == '-');
        let label = |l: &str| !l.is_empty() && l.chars().all(|c| c.is_alphanumeric() || c == '-' || c == '_');
        let email = core.split_once('@').is_some_and(|(a, b)| !a.is_empty() && !b.is_empty());
        let dns = core.contains('.') && core.split('.').all(label) && core.chars().any(char::is_alphabetic);
        if email || dns {
            let lead = &run[..run.find(core).unwrap_or(0)];
            let trail = &run[run.find(core).unwrap_or(0) + core.len()..];
            out.push_str(lead);
            out.push_str("a name");
            out.push_str(trail);
        } else {
            out.push_str(run);
        }
        run.clear();
    };
    for c in s.chars() {
        if part(c) {
            run.push(c);
        } else {
            flush(&mut run, &mut out);
            out.push(c);
        }
    }
    flush(&mut run, &mut out);
    out
}

/// The server's own words, cleaned. Only `clean` makes one. Shown on screen as text; never put
/// in the export (owner's decision, F-1).
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(transparent)]
pub struct ServerText(String);

impl ServerText {
    pub const MAX_CHARS: usize = 200;

    /// Lossy decode; drop control and invisible format characters; every kind of whitespace to
    /// one space; the trust markers out; known names, then every IP address, e-mail address and
    /// DNS-like name replaced; cut to 200 characters on a char boundary.
    pub fn clean(raw: &[u8], known: &Known) -> Self {
        let text = String::from_utf8_lossy(raw);
        let mut s = String::with_capacity(text.len());
        for c in text.chars() {
            if c.is_whitespace() {
                s.push(' ');
            } else if !(c.is_control() || invisible(c)) {
                s.push(c);
            }
        }
        let mut s = collapse(&s);
        for marker in [trust::MARKER.trim_end(), trust::LOGIN_MARKER.trim_end()] {
            loop {
                let next = replace_folded(&s, marker, "[removed]", false);
                if next == s {
                    break;
                }
                s = next;
            }
        }
        let s = known.replace(&s);
        let s = replace_addresses(&s);
        let s = collapse(&replace_name_runs(&s));
        let s = if s.chars().count() > Self::MAX_CHARS {
            let mut cut: String = s.chars().take(Self::MAX_CHARS - 1).collect();
            cut.push('…');
            cut
        } else {
            s
        };
        Self(s)
    }
    #[cfg(test)]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

// ───────────── The run ─────────────

struct Runner<'a> {
    ev: Evidence,
    known: Known,
    target: TargetInfo,
    sent: [Option<StageEvent>; 9],
    emit: &'a (dyn Fn(StageEvent) + Send + Sync),
}

impl Runner<'_> {
    /// Sends every stage that is newly decided (or changed).
    fn publish(&mut self) {
        for (i, x) in evaluate(&self.ev).into_iter().enumerate() {
            if let Some(x) = x {
                if self.sent[i].as_ref() != Some(&x) {
                    (self.emit)(x.clone());
                    self.sent[i] = Some(x);
                }
            }
        }
    }
    fn running(&self, stages: std::ops::RangeInclusive<u8>) {
        for stage in stages {
            if self.sent[stage as usize - 1].is_none() {
                (self.emit)(st(stage, Outcome::Running, Code::Checking));
            }
        }
    }
    fn stopped(&self) -> bool {
        self.sent.iter().flatten().any(|s| s.result == Outcome::Failed)
    }
}

async fn gather(r: &mut Runner<'_>, ask: &Ask, env: &dyn DiagEnv, limits: Limits, place: Place) {
    let Place { slot, resolving } = place;
    r.running(1..=5);
    let mobile = env.mobile();
    let cli = async {
        if mobile {
            None
        } else {
            Some(tokio::time::timeout(limits.cli, env.status(limits.cli)).await.unwrap_or(CliOutcome::TimedOut))
        }
    };
    let lookup = async {
        // The resolver gets a clone: the run keeps its place until it ends (R-1), and the
        // resolver thread keeps it until the OS returns, even after a cancel (F-7).
        match tokio::time::timeout(limits.lookup, env.lookup(ask.host.clone(), ask.port, Hold { _slot: slot.clone(), _resolving: resolving })).await {
            Ok(Ok(v)) => v,
            _ => Vec::new(),
        }
    };
    let (cli, addrs) = tokio::join!(cli, lookup);
    // One lookup, the first address (D3); all later evidence comes from that one socket.
    let first = addrs.first().copied();
    r.target.addr = first.map(|a| AddrClass::of(a.ip()));
    r.ev.target = Some(first.map(|a| a.ip()));
    let mut self_status = None;
    r.ev.tailscale = Some(match cli {
        None => Ts::Device,
        Some(CliOutcome::NoCli) => Ts::NoCli,
        Some(CliOutcome::Failed | CliOutcome::TimedOut) => Ts::CliError,
        Some(CliOutcome::Ok(json)) => match parse_status(&json, &mut r.known) {
            None => Ts::CliError,
            Some(status) => {
                let peer = status.find(first.map(|a| a.ip()), &ask.host, &mut r.known);
                let host = ask.host.trim_end_matches('.').to_ascii_lowercase();
                let magic = host.ends_with(".ts.net")
                    || status.suffix.as_ref().is_some_and(|x| host.ends_with(&format!(".{}", x.to_ascii_lowercase())))
                    || status.peers.iter().any(|(_, names)| names_match(names, &host));
                if magic && r.target.name == NameKind::Other {
                    r.target.name = NameKind::MagicDns;
                }
                let ts = Ts::Status { backend: status.backend, self_ips: !status.self_status.ips.is_empty(), peer };
                self_status = Some(status.self_status);
                ts
            }
        },
    });
    r.publish();
    // D4: an S1-S3 failure means no connection at all.
    if r.stopped() {
        return;
    }
    let Some(addr) = first else {
        r.ev.reach = Some(Err(Reach::Unresolved));
        r.publish();
        return;
    };
    let conn = match tokio::time::timeout(limits.connect, env.connect(addr)).await {
        Err(_) => Err(Reach::TimedOut),
        Ok(Err(e)) => Err(Reach::from_io(e.kind())),
        Ok(Ok(c)) => Ok(c),
    };
    let conn = match conn {
        Err(reach) => {
            r.ev.reach = Some(Err(reach));
            r.publish();
            return;
        }
        Ok(c) => c,
    };
    // S2 from this socket's own addresses (SEC-6), never a second lookup.
    r.ev.carriage = Some(trust::carriage(conn.peer.ip(), conn.local.ip(), self_status.as_ref(), mobile));
    r.ev.reach = Some(Ok(()));
    r.publish();
    if r.stopped() {
        return; // S2: not through Tailscale; the socket closes here, before S6
    }
    r.running(6..=9);
    let p = probe::probe(conn.r, conn.w, limits.probe).await;
    if let End::Refused(raw) = &p.end {
        r.ev.reason = Some(ServerText::clean(raw, &r.known));
    }
    r.ev.pinned = trust::pinned(&trust::endpoint(&ask.host, ask.port));
    r.ev.probe = Some(p);
    r.publish();
}

/// One run: every stage is sent through `emit` as it is decided; the report comes at the end.
pub async fn run(ask: &Ask, env: &dyn DiagEnv, limits: Limits, meta: &Meta, place: Place, emit: &(dyn Fn(StageEvent) + Send + Sync)) -> Report {
    let name = if ask.host.parse::<IpAddr>().is_ok() { NameKind::Address } else { NameKind::Other };
    let mut r = Runner {
        ev: Evidence { port: ask.port, prior: ask.prior, ..Default::default() },
        known: Known::target(&ask.host),
        target: TargetInfo { addr: None, name, port: ask.port, username_set: ask.username_set },
        sent: Default::default(),
        emit,
    };
    let _ = tokio::time::timeout(limits.whole, gather(&mut r, ask, env, limits, place)).await;
    r.ev.over = true;
    r.publish();
    let stages: Vec<StageEvent> = r.sent.into_iter().flatten().collect();
    let earlier = ask.prior.map(|kind| Earlier { kind, stage: stage_of(kind) });
    let export = export_text(&stages, &r.target, earlier.as_ref(), meta);
    Report { stages, earlier, target: r.target, export }
}

// ───────────── Export ─────────────

fn name_of<T: Serialize>(v: &T) -> String {
    serde_json::to_value(v).ok().and_then(|v| v.as_str().map(str::to_string)).unwrap_or_default()
}

/// The stage names, as the screen says them, with "machine" for the machine's name (UX-7).
fn stage_name(stage: u8, port: u16, mobile: bool) -> String {
    match stage {
        1 if mobile => "Tailscale on this device".into(),
        1 => "Tailscale on this computer".into(),
        2 => "Connection through Tailscale".into(),
        3 => "Machine on your tailnet".into(),
        4 => "Path".into(),
        5 => format!("Port {port}"),
        6 => "VNC server".into(),
        7 => "Login methods".into(),
        8 => "Server identity".into(),
        _ => "Login".into(),
    }
}

fn result_words(o: Outcome) -> &'static str {
    match o {
        Outcome::Running => "checking",
        Outcome::Passed => "passed",
        Outcome::Failed => "failed",
        Outcome::CantCheck => "can't check",
        Outcome::NotChecked => "not checked",
        Outcome::Info => "info",
    }
}

fn list(types: &[u32]) -> String {
    types.iter().map(u32::to_string).collect::<Vec<_>>().join(", ")
}

/// `YYYY-MM-DDTHH:MM:SSZ` from seconds since 1970 (days to civil date, no crate).
pub fn utc(secs: u64) -> String {
    let days = (secs / 86_400) as i64;
    let rem = secs % 86_400;
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z", rem / 3600, rem % 3600 / 60, rem % 60)
}

/// Plain text for support, from the typed results only: no server text, no names, no
/// addresses, no fingerprints.
fn export_text(stages: &[StageEvent], target: &TargetInfo, earlier: Option<&Earlier>, meta: &Meta) -> String {
    let mut out = String::new();
    let version: String = meta.version.chars().filter(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '+')).take(32).collect();
    let _ = writeln!(out, "Glance connection check");
    let _ = writeln!(out, "Glance {version} · {} · {}", meta.os, utc(meta.now));
    let addr = target.addr.map_or("name not resolved", AddrClass::words);
    let name = match target.name {
        NameKind::Address => "IP address",
        NameKind::MagicDns => "MagicDNS name",
        NameKind::Other => "other name",
    };
    let user = if target.username_set { "set" } else { "not set" };
    let _ = writeln!(out, "Target: {addr} ({name}), port {} · username {user}", target.port);
    match earlier {
        Some(e) => {
            let at = match (e.stage, e.kind) {
                (Some(s), _) => format!("S{s}"),
                (None, FailKind::Dropped | FailKind::Closed | FailKind::Silent) => "was connected, then lost".into(),
                (None, _) => "no stage".into(),
            };
            let _ = writeln!(out, "Earlier failure: {} ({at})", name_of(&e.kind));
        }
        None => {
            let _ = writeln!(out, "Earlier failure: none (checked on request)");
        }
    }
    let (mut rfb, mut types, mut identity) = ("-".to_string(), "-".to_string(), "-".to_string());
    for s in stages {
        let mut detail = vec![name_of(&s.code)];
        let d = &s.data;
        if let Some(r) = &d.relay {
            detail.push(r.0.clone());
        }
        if let Some(io) = d.io {
            detail.push(io.into());
        }
        if let Some(a) = d.addr.filter(|_| s.stage == 1 || s.result == Outcome::Failed) {
            detail.push(a.words().into());
        }
        if let Some(v) = d.rfb {
            rfb = format!("{}.{}", v.major, v.minor);
        }
        if let Some(t) = &d.types {
            types = list(t);
            if s.result == Outcome::Failed {
                detail.push(format!("types {}", list(t)));
            }
        }
        if d.reason.is_some() {
            detail.push("the server's message is shown on screen only".into());
        }
        if s.stage == 8 {
            identity = match (d.pinned, s.code) {
                (Some(k), Code::Remembered) => format!("{}, remembered", name_of(&k)),
                (Some(k), _) => format!("{}, remembered before", name_of(&k)),
                (None, Code::NotRemembered) => "not remembered".into(),
                (None, Code::CannotProve) => "none (this login can't prove it)".into(),
                _ => "-".into(),
            };
        }
        if s.earlier {
            detail.push("when you connected".into());
        }
        let _ = writeln!(out, "S{} {}: {} ({})", s.stage, stage_name(s.stage, target.port, meta.mobile), result_words(s.result), detail.join(", "));
    }
    let _ = write!(out, "RFB: {rfb} · security types: {types} · identity: {identity}");
    out
}

// ───────────── Runs in flight ─────────────

struct Entry {
    id: u64,
    endpoint: String,
    /// Dropping it cancels the run.
    _cancel: oneshot::Sender<()>,
    /// The run's place, shared with the run (and its resolver), so a run replacing this one can
    /// take it over instead of needing a free one (R-2), once no resolver is running on it.
    slot: Slot,
    /// More than one holder: the run hasn't finished its lookup (its resolver may be blocked).
    resolving: Arc<()>,
}

/// The live checks, keyed by "window label:run id", beside (never inside) the tabs' records.
pub struct Registry {
    runs: Mutex<(std::collections::HashMap<String, Entry>, u64)>,
    slots: Arc<Semaphore>,
}

impl Default for Registry {
    fn default() -> Self {
        Self { runs: Mutex::default(), slots: Arc::new(Semaphore::new(MAX_RUNS)) }
    }
}

pub struct Ticket {
    key: String,
    id: u64,
    cancel: oneshot::Receiver<()>,
    place: Place,
}

impl Registry {
    /// Starts a run. A run for the same endpoint in the same window (or the same run id) is
    /// cancelled and the new run takes over its place. Otherwise `busy` when all places are taken
    /// (live runs, or resolvers still working); then nothing is cancelled.
    pub fn begin(&self, window: &str, run: u32, endpoint: &str) -> Result<Ticket, DiagError> {
        let key = format!("{window}:{run}");
        let prefix = format!("{window}:");
        let mut g = self.runs.lock().unwrap();
        let old: Vec<String> = g.0.iter().filter(|(k, e)| **k == key || (k.starts_with(&prefix) && e.endpoint == endpoint)).map(|(k, _)| k.clone()).collect();
        // Capacity first: a replaced run's place, else a free one. Nothing is cancelled before this.
        // A place is reused only once its run's lookup is over: a resolver blocked on a slow name
        // keeps its place, so repeated checks can't pile up resolver threads (F-7).
        let reusable = old.iter().filter_map(|k| g.0.get(k)).find(|e| Arc::strong_count(&e.resolving) == 1);
        let slot = match reusable {
            Some(e) => e.slot.clone(),
            None => Arc::new(self.slots.clone().try_acquire_owned().map_err(|_| DiagError::busy())?),
        };
        let place = Place::new(slot.clone());
        let dropped: Vec<Entry> = old.iter().filter_map(|k| g.0.remove(k)).collect();
        g.1 += 1;
        let id = g.1;
        let (tx, rx) = oneshot::channel();
        g.0.insert(key.clone(), Entry { id, endpoint: endpoint.to_string(), _cancel: tx, slot, resolving: place.resolving.clone() });
        drop(g);
        drop(dropped);
        Ok(Ticket { key, id, cancel: rx, place })
    }
    fn finish(&self, key: &str, id: u64) {
        let mut g = self.runs.lock().unwrap();
        if g.0.get(key).is_some_and(|e| e.id == id) {
            let gone = g.0.remove(key);
            drop(g);
            drop(gone);
        }
    }
    /// Cancels this window's run `run`; another window's runs can't be named.
    pub fn cancel(&self, window: &str, run: u32) {
        let gone = self.runs.lock().unwrap().0.remove(&format!("{window}:{run}"));
        drop(gone);
    }
    /// A window closed: its runs end.
    pub fn end_window(&self, window: &str) {
        let prefix = format!("{window}:");
        let mut g = self.runs.lock().unwrap();
        let keys: Vec<String> = g.0.keys().filter(|k| k.starts_with(&prefix)).cloned().collect();
        let gone: Vec<Entry> = keys.iter().filter_map(|k| g.0.remove(k)).collect();
        drop(g);
        drop(gone);
    }
    #[cfg(test)]
    pub fn live(&self) -> usize {
        self.runs.lock().unwrap().0.len()
    }
}

/// The `diagnose` command: validates, registers, runs until done or cancelled.
pub async fn diagnose(
    reg: &Registry,
    window: &str,
    ask: Ask,
    env: &dyn DiagEnv,
    limits: Limits,
    meta: &Meta,
    emit: &(dyn Fn(StageEvent) + Send + Sync),
) -> Result<Report, DiagError> {
    let ask = ask.validated()?;
    let ticket = reg.begin(window, ask.run, &trust::endpoint(&ask.host, ask.port))?;
    let Ticket { key, id, cancel, place } = ticket;
    let result = tokio::select! {
        r = run(&ask, env, limits, meta, place, emit) => Ok(r),
        // Cancel, a newer run for the endpoint, the window closing: the socket and the CLI go.
        _ = cancel => Err(DiagError::cancelled()),
    };
    reg.finish(&key, id);
    result
}

// ───────────── Fakes for tests ─────────────

#[cfg(test)]
pub mod fake {
    use super::*;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::sync::Condvar;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    pub enum Cli {
        Says(CliOutcome),
        Hangs,
    }
    pub enum Lookup {
        Addrs(Vec<SocketAddr>),
        Fails,
        Hangs,
        /// Blocks a real blocking thread (holding the slot) until released.
        Blocks(Arc<(Mutex<bool>, Condvar)>),
    }
    pub enum Server {
        /// Accepts, sends these bytes, then records what it gets until the client closes.
        Says(Vec<u8>),
        Refuses(io::ErrorKind),
        /// The TCP connect never completes.
        Hangs,
        /// Accepts, then never sends a byte (the probe waits).
        Silent,
    }

    pub struct Fake {
        pub mobile: bool,
        pub cli: Cli,
        pub lookup: Lookup,
        pub server: Server,
        pub local: SocketAddr,
        pub connects: Mutex<Vec<SocketAddr>>,
        pub lookups: AtomicUsize,
        pub statuses: AtomicUsize,
        pub received: Arc<Mutex<Vec<u8>>>,
        pub closed: Arc<AtomicBool>,
        pub connected: Arc<tokio::sync::Notify>,
        /// Resolver threads blocked right now, and the most at once.
        pub blocked: Arc<AtomicUsize>,
        pub most_blocked: Arc<AtomicUsize>,
    }

    pub const TARGET: &str = "100.101.102.103:5900";

    impl Default for Fake {
        fn default() -> Self {
            Self {
                mobile: false,
                cli: Cli::Says(CliOutcome::Ok(status("Running", peer(true, "", "fra")))),
                lookup: Lookup::Addrs(vec![TARGET.parse().unwrap()]),
                server: Server::Says(hello_types(&[2, 30, 5])),
                local: "100.101.1.2:50123".parse().unwrap(),
                connects: Mutex::default(),
                lookups: AtomicUsize::new(0),
                statuses: AtomicUsize::new(0),
                received: Arc::default(),
                closed: Arc::default(),
                connected: Arc::default(),
                blocked: Arc::default(),
                most_blocked: Arc::default(),
            }
        }
    }

    pub fn hello_types(types: &[u8]) -> Vec<u8> {
        let mut v = b"RFB 003.008\n".to_vec();
        v.push(types.len() as u8);
        v.extend(types);
        v
    }

    pub fn refusal(reason: &[u8]) -> Vec<u8> {
        let mut v = b"RFB 003.008\n".to_vec();
        v.push(0);
        v.extend((reason.len() as u32).to_be_bytes());
        v.extend(reason);
        v
    }

    /// A made-up tailnet: documentation ranges and invented names only.
    pub fn status(backend: &str, peer: serde_json::Value) -> String {
        serde_json::json!({
            "BackendState": backend,
            "MagicDNSSuffix": "example-tail.ts.net",
            "CurrentTailnet": { "Name": "example-tail.ts.net", "MagicDNSSuffix": "example-tail.ts.net" },
            "Self": {
                "DNSName": "this-pc.example-tail.ts.net.",
                "HostName": "THIS-PC",
                "TailscaleIPs": ["100.101.1.2", "fd7a:115c:a1e0::12"]
            },
            "Peer": {
                "nodekey:1": peer,
                "nodekey:2": {
                    "DNSName": "other-box.example-tail.ts.net.", "HostName": "Other-Box",
                    "TailscaleIPs": ["100.101.9.9"], "Online": true
                }
            }
        })
        .to_string()
    }

    pub fn peer(online: bool, cur_addr: &str, relay: &str) -> serde_json::Value {
        serde_json::json!({
            "DNSName": "secret-host.example-tail.ts.net.",
            "HostName": "Secret-Host",
            "TailscaleIPs": ["100.101.102.103", "fd7a:115c:a1e0::5"],
            "Online": online,
            "CurAddr": cur_addr,
            "Relay": relay,
            "Active": true,
            "Addrs": ["192.168.1.20:41641", "203.0.113.7:41641"]
        })
    }

    impl DiagEnv for Fake {
        fn mobile(&self) -> bool {
            self.mobile
        }
        fn status(&self, _limit: Duration) -> BoxFut<'_, CliOutcome> {
            self.statuses.fetch_add(1, Ordering::SeqCst);
            Box::pin(async move {
                match &self.cli {
                    Cli::Says(o) => o.clone(),
                    Cli::Hangs => std::future::pending().await,
                }
            })
        }
        fn lookup(&self, _host: String, _port: u16, hold: Hold) -> BoxFut<'_, io::Result<Vec<SocketAddr>>> {
            self.lookups.fetch_add(1, Ordering::SeqCst);
            Box::pin(async move {
                match &self.lookup {
                    Lookup::Addrs(a) => {
                        drop(hold);
                        Ok(a.clone())
                    }
                    Lookup::Fails => Err(io::Error::from(io::ErrorKind::NotFound)),
                    Lookup::Hangs => std::future::pending().await,
                    Lookup::Blocks(gate) => {
                        let gate = gate.clone();
                        let (now, most) = (self.blocked.clone(), self.most_blocked.clone());
                        let job = tokio::task::spawn_blocking(move || {
                            let _hold = hold;
                            let n = now.fetch_add(1, Ordering::SeqCst) + 1;
                            most.fetch_max(n, Ordering::SeqCst);
                            let (m, cv) = &*gate;
                            let mut open = m.lock().unwrap();
                            while !*open {
                                open = cv.wait(open).unwrap();
                            }
                            now.fetch_sub(1, Ordering::SeqCst);
                        });
                        let _ = job.await;
                        Ok(vec![TARGET.parse().unwrap()])
                    }
                }
            })
        }
        fn connect(&self, addr: SocketAddr) -> BoxFut<'_, io::Result<Conn>> {
            self.connects.lock().unwrap().push(addr);
            Box::pin(async move {
                match &self.server {
                    Server::Refuses(k) => Err(io::Error::from(*k)),
                    Server::Hangs => std::future::pending().await,
                    Server::Silent => {
                        let (client, mut server) = tokio::io::duplex(1 << 16);
                        tokio::spawn(async move {
                            let mut buf = [0u8; 64];
                            while matches!(server.read(&mut buf).await, Ok(n) if n > 0) {}
                        });
                        let (cr, cw) = tokio::io::split(client);
                        Ok(Conn { r: Box::new(cr), w: Box::new(cw), peer: addr, local: self.local })
                    }
                    Server::Says(bytes) => {
                        let (client, server) = tokio::io::duplex(1 << 16);
                        let (cr, cw) = tokio::io::split(client);
                        let (mut sr, mut sw) = tokio::io::split(server);
                        let (bytes, received, closed) = (bytes.clone(), self.received.clone(), self.closed.clone());
                        tokio::spawn(async move {
                            let _ = sw.write_all(&bytes).await;
                            let mut buf = [0u8; 256];
                            loop {
                                match sr.read(&mut buf).await {
                                    Ok(0) | Err(_) => break,
                                    Ok(n) => received.lock().unwrap().extend_from_slice(&buf[..n]),
                                }
                            }
                            closed.store(true, Ordering::SeqCst);
                            drop(sw);
                        });
                        self.connected.notify_one();
                        Ok(Conn { r: Box::new(cr), w: Box::new(cw), peer: addr, local: self.local })
                    }
                }
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::fake::*;
    use super::*;
    use std::sync::atomic::Ordering;

    const O_: Outcome = Outcome::Passed;

    fn meta() -> Meta {
        Meta { version: "0.3.0".into(), os: "windows", mobile: false, now: 1_797_416_523 }
    }

    fn ask(host: &str, prior: Option<FailKind>) -> Ask {
        Ask { run: 1, host: host.into(), port: 5900, username_set: true, prior }
    }

    fn slot() -> Place {
        Place::new(Arc::new(Arc::new(Semaphore::new(1)).try_acquire_owned().unwrap()))
    }

    /// Runs a check with a fake, collecting every event sent.
    async fn check(fake: &Fake, host: &str, prior: Option<FailKind>, limits: Limits) -> (Report, Vec<StageEvent>) {
        let events = Mutex::new(Vec::new());
        let emit = |e: StageEvent| events.lock().unwrap().push(e);
        let r = run(&ask(host, prior), fake, limits, &meta(), slot(), &emit).await;
        (r, events.into_inner().unwrap())
    }

    fn at(r: &Report, stage: u8) -> &StageEvent {
        &r.stages[stage as usize - 1]
    }

    /// Evidence for a healthy tailnet machine with everything found, before any edit.
    fn healthy() -> Evidence {
        Evidence {
            tailscale: Some(Ts::Status {
                backend: Backend::Running,
                self_ips: true,
                peer: Some(PeerFacts { ips: vec![], online: Some(true), expired: false, direct: true, relayed: false, region: None }),
            }),
            target: Some(Some("100.101.102.103".parse().unwrap())),
            carriage: Some(trust::Carriage::Confirmed),
            reach: Some(Ok(())),
            port: 5900,
            probe: Some(probe::Probe { hello: Some((3, 8)), end: End::Types(vec![2, 30, 5]) }),
            reason: None,
            pinned: None,
            prior: None,
            over: true,
        }
    }

    fn eval(e: &Evidence) -> Vec<(u8, Outcome, Code)> {
        evaluate(e).into_iter().map(|s| s.map(|s| (s.stage, s.result, s.code)).unwrap()).collect()
    }

    fn row(e: &Evidence, stage: u8) -> (Outcome, Code) {
        let v = eval(e);
        (v[stage as usize - 1].1, v[stage as usize - 1].2)
    }

    /// Every stage after the first failed one reads "not checked" (or kept its earlier result
    /// when the failure was found later, S2).
    fn after_fail_not_checked(e: &Evidence, failed_at: u8) {
        for (stage, o, c) in eval(e) {
            if stage > failed_at && stage >= 5 {
                assert_eq!((o, c), (Outcome::NotChecked, Code::NotChecked), "S{stage} after S{failed_at}");
            }
        }
    }

    /// FR-3: one case per row of the stage table.
    #[test]
    fn evaluate_rows() {
        use Code as C;
        use Outcome as O;
        let ok = healthy();
        assert_eq!(
            eval(&ok),
            vec![
                (1, O_, C::Running),
                (2, O_, C::Carried),
                (3, O_, C::Online),
                (4, O::Info, C::Direct),
                (5, O_, C::Open),
                (6, O_, C::Rfb),
                (7, O_, C::Offers),
                (8, O::Info, C::NotRemembered),
                (9, O::Info, C::NotTested)
            ]
        );
        let status = |backend, self_ips, peer: Option<PeerFacts>| Some(Ts::Status { backend, self_ips, peer });
        let p = PeerFacts { online: Some(true), ..Default::default() };
        // S1
        for (b, want) in [
            (Backend::Stopped, (O::Failed, C::Stopped)),
            (Backend::NeedsLogin, (O::Failed, C::NeedsLogin)),
            (Backend::NeedsMachineAuth, (O::Failed, C::NeedsApproval)),
            (Backend::Other, (O::CantCheck, C::Starting)),
        ] {
            let e = Evidence { tailscale: status(b, true, Some(p.clone())), ..healthy() };
            assert_eq!(row(&e, 1), want);
            if want.0 == O::Failed {
                for s in 2..=9 {
                    assert_eq!(row(&e, s), (O::NotChecked, C::NotChecked));
                }
            } else {
                assert_eq!(row(&e, 2), (O::CantCheck, C::Unknown), "S2 never decided without a running Tailscale");
            }
        }
        for (ts, code) in [(Ts::NoCli, C::NoCli), (Ts::CliError, C::CliError), (Ts::Device, C::Device)] {
            let e = Evidence { tailscale: Some(ts), ..healthy() };
            for s in 1..=4 {
                assert_eq!(row(&e, s), (O::CantCheck, code));
            }
            assert_eq!(row(&e, 5), (O_, C::Open), "S5-S9 still run");
        }
        // S2
        let e = Evidence { carriage: Some(trust::Carriage::NotCarried), ..healthy() };
        assert_eq!(row(&e, 2), (O::Failed, C::NotCarried));
        assert_eq!(row(&e, 5), (O_, C::Open));
        after_fail_not_checked(&e, 5);
        let e = Evidence { carriage: Some(trust::Carriage::Unknown), ..healthy() };
        assert_eq!(row(&e, 2), (O::CantCheck, C::Unknown));
        let e = Evidence { tailscale: status(Backend::Running, false, Some(p.clone())), ..healthy() };
        assert_eq!(row(&e, 2), (O::CantCheck, C::Unknown), "no Self.TailscaleIPs");
        // S3, S4
        let e = Evidence { tailscale: status(Backend::Running, true, Some(PeerFacts { online: Some(false), ..p.clone() })), ..healthy() };
        assert_eq!(row(&e, 3), (O::Failed, C::Offline));
        assert_eq!(row(&e, 2), (O::NotChecked, C::NotChecked));
        after_fail_not_checked(&e, 3);
        let e = Evidence { tailscale: status(Backend::Running, true, Some(PeerFacts { expired: true, ..p.clone() })), ..healthy() };
        assert_eq!(row(&e, 3), (O::Failed, C::KeyExpired));
        let e = Evidence { tailscale: status(Backend::Running, true, Some(PeerFacts { online: None, ..p.clone() })), ..healthy() };
        assert_eq!(row(&e, 3), (O::CantCheck, C::Missing));
        let e = Evidence { tailscale: status(Backend::Running, true, None), ..healthy() };
        assert_eq!((row(&e, 3), row(&e, 4)), ((O::Info, C::NotAPeer), (O::NotChecked, C::NotChecked)));
        let relayed = PeerFacts { relayed: true, region: Region::parse("fra"), ..p.clone() };
        let e = Evidence { tailscale: status(Backend::Running, true, Some(relayed)), ..healthy() };
        assert_eq!(row(&e, 4), (O::Info, C::Relayed));
        assert_eq!(evaluate(&e)[3].as_ref().unwrap().data.relay, Region::parse("fra"));
        let e = Evidence { tailscale: status(Backend::Running, true, Some(p.clone())), ..healthy() };
        assert_eq!(row(&e, 4), (O::Info, C::Unknown), "neither CurAddr nor Relay");
        // S5
        for (reach, code) in [
            (Reach::Unresolved, C::Unresolved),
            (Reach::Refused, C::Refused),
            (Reach::TimedOut, C::TimedOut),
            (Reach::NoRoute, C::NoRoute),
            (Reach::Other(io::ErrorKind::ConnectionReset), C::Other),
        ] {
            let e = Evidence { reach: Some(Err(reach)), carriage: None, probe: None, ..healthy() };
            assert_eq!(row(&e, 5), (O::Failed, code));
            assert_eq!(row(&e, 2), (O::NotChecked, C::NotChecked));
            after_fail_not_checked(&e, 5);
        }
        // S6, S7
        let probed = |hello, end| Evidence { probe: Some(probe::Probe { hello, end }), ..healthy() };
        assert_eq!(row(&probed(None, End::NotVnc), 6), (O::Failed, C::NotVnc));
        after_fail_not_checked(&probed(None, End::NotVnc), 6);
        assert_eq!(row(&probed(None, End::ClosedBeforeHello), 6), (O::Failed, C::ClosedBeforeHello));
        assert_eq!(row(&probed(None, End::TimedOut), 6), (O::CantCheck, C::TookTooLong));
        assert_eq!(row(&probed(Some((3, 8)), End::Refused(vec![])), 7), (O::Failed, C::Refused));
        after_fail_not_checked(&probed(Some((3, 8)), End::Refused(vec![])), 7);
        assert_eq!(row(&probed(Some((3, 8)), End::Types(vec![16, 286])), 7), (O::Failed, C::NoneSupported));
        assert_eq!(row(&probed(Some((3, 8)), End::Closed), 7), (O::Failed, C::Closed));
        assert_eq!(row(&probed(Some((3, 8)), End::TimedOut), 7), (O::CantCheck, C::TookTooLong));
        // S8: never "passed" (SEC-5); a remembered identity is info.
        let s8 = |pinned, types: Vec<u32>, prior| Evidence {
            pinned,
            prior,
            probe: Some(probe::Probe { hello: Some((3, 8)), end: End::Types(types) }),
            ..healthy()
        };
        let cases = [
            (s8(Some(trust::Kind::Rsa), vec![5, 2], None), (O::Info, C::Remembered)),
            (s8(Some(trust::Kind::Rsa), vec![129], None), (O::Info, C::Remembered)),
            (s8(Some(trust::Kind::Tls), vec![19], None), (O::Info, C::Remembered)),
            (s8(Some(trust::Kind::Rsa), vec![2, 30], None), (O::Failed, C::Downgrade)),
            (s8(Some(trust::Kind::Tls), vec![5], None), (O::Failed, C::Downgrade)),
            (s8(None, vec![2, 30], None), (O::Info, C::CannotProve)),
            (s8(None, vec![1], None), (O::Info, C::CannotProve)),
            (s8(None, vec![19, 2], None), (O::Info, C::NotRemembered)),
            (s8(None, vec![5], Some(FailKind::Untrusted)), (O::Failed, C::Untrusted)),
            (s8(Some(trust::Kind::Rsa), vec![5], Some(FailKind::Tampered)), (O::Failed, C::Tampered)),
            (s8(Some(trust::Kind::Rsa), vec![5], Some(FailKind::Downgrade)), (O::Failed, C::Downgrade)),
        ];
        for (e, want) in &cases {
            assert_eq!(row(e, 8), *want);
            assert_ne!(row(e, 8).0, O::Passed);
            if want.0 == O::Failed {
                assert_eq!(row(e, 9), (O::NotChecked, C::NotChecked));
            }
        }
        // S9
        for (prior, code) in [(FailKind::LoginFailed, C::LoginFailed), (FailKind::NeedsLogin, C::NeedsLogin), (FailKind::LoginTimeout, C::Slow)] {
            let e = Evidence { prior: Some(prior), ..healthy() };
            assert_eq!(row(&e, 9), (O::Failed, code));
            assert!(evaluate(&e)[8].as_ref().unwrap().earlier);
            for s in 1..=8 {
                assert_ne!(row(&e, s).0, O::Failed, "only the login failed");
            }
        }
        // Nothing decided yet: nothing sent; at the end, open stages took too long.
        let pending = Evidence { tailscale: None, ..healthy() };
        assert!(evaluate(&Evidence { over: false, ..pending.clone() }).iter().all(Option::is_none));
        assert!(eval(&pending).iter().all(|(_, o, c)| (*o, *c) == (O::CantCheck, C::TookTooLong)));
    }

    /// FR-4: each original kind marks its stage (or none), and the report says where.
    #[test]
    fn prior_kind_marks_stage() {
        use FailKind::*;
        let all = [
            Other, Unreachable, Dropped, Closed, LoginTimeout, Silent, LoginFailed, Untrusted, Unverified, Downgrade, Refused, Tampered,
            NeedsLogin, Protocol, Cancelled, NotResumable,
        ];
        for kind in all {
            let e = Evidence { prior: Some(kind), ..healthy() };
            let failed: Vec<u8> = evaluate(&e).iter().flatten().filter(|s| s.result == Outcome::Failed).map(|s| s.stage).collect();
            let marked: Vec<u8> = evaluate(&e).iter().flatten().filter(|s| s.earlier).map(|s| s.stage).collect();
            let want = match stage_of(kind) {
                Some(5) | None => vec![], // reproduced or not, never invented
                Some(s) => vec![s],
            };
            assert_eq!(failed, want, "{kind:?}");
            assert_eq!(marked, want, "{kind:?}");
        }
        assert_eq!(stage_of(Unreachable), Some(5));
        for k in [Dropped, Closed, Silent] {
            assert_eq!(stage_of(k), None);
        }
    }

    /// R-4: an earlier `protocol` blames S6 only when this run finds nothing wrong at S6 or S7.
    /// R-6: a 3.3 server's own choice passes S7 only if `connect` takes it (1 or 2).
    #[test]
    fn protocol_and_rfb33_types() {
        let with = |hello, end| Evidence { prior: Some(FailKind::Protocol), probe: Some(probe::Probe { hello: Some(hello), end }), ..healthy() };
        let e = with((3, 8), End::Types(vec![16]));
        assert_eq!((row(&e, 6), row(&e, 7)), ((Outcome::Passed, Code::Rfb), (Outcome::Failed, Code::NoneSupported)));
        assert!(!evaluate(&e)[5].as_ref().unwrap().earlier);
        let e = with((3, 8), End::Closed);
        assert_eq!((row(&e, 6), row(&e, 7)), ((Outcome::Passed, Code::Rfb), (Outcome::Failed, Code::Closed)));
        let e = with((3, 8), End::Types(vec![2]));
        assert_eq!(row(&e, 6), (Outcome::Failed, Code::Protocol), "nothing reproduced: the earlier failure stands");
        assert!(evaluate(&e)[5].as_ref().unwrap().earlier);
        for t in [5, 19, 30, 129] {
            let e = Evidence { probe: Some(probe::Probe { hello: Some((3, 3)), end: End::Types(vec![t]) }), ..healthy() };
            assert_eq!(row(&e, 7), (Outcome::Failed, Code::NoneSupported), "3.3 type {t}");
        }
        for t in [1, 2] {
            let e = Evidence { probe: Some(probe::Probe { hello: Some((3, 3)), end: End::Types(vec![t]) }), ..healthy() };
            assert_eq!(row(&e, 7), (Outcome::Passed, Code::Offers), "3.3 type {t}");
        }
        let e = Evidence { probe: Some(probe::Probe { hello: Some((3, 8)), end: End::Types(vec![30]) }), ..healthy() };
        assert_eq!(row(&e, 7), (Outcome::Passed, Code::Offers));
    }

    #[tokio::test]
    async fn prior_in_report() {
        let (r, _) = check(&Fake::default(), "100.101.102.103", Some(FailKind::Dropped), Limits::default()).await;
        assert_eq!(r.earlier, Some(Earlier { kind: FailKind::Dropped, stage: None }));
        assert!(r.export.contains("Earlier failure: dropped (was connected, then lost)"), "{}", r.export);
        let (r, _) = check(&Fake::default(), "100.101.102.103", Some(FailKind::LoginFailed), Limits::default()).await;
        assert_eq!(r.earlier, Some(Earlier { kind: FailKind::LoginFailed, stage: Some(9) }));
        assert_eq!((at(&r, 9).result, at(&r, 9).code), (Outcome::Failed, Code::LoginFailed));
    }

    fn parsed(json: &str) -> Option<DiagStatus> {
        parse_status(json, &mut Known::default())
    }

    #[test]
    fn parse_status_states() {
        for (state, b) in [
            ("Running", Backend::Running),
            ("Stopped", Backend::Stopped),
            ("NeedsLogin", Backend::NeedsLogin),
            ("NeedsMachineAuth", Backend::NeedsMachineAuth),
            ("Starting", Backend::Other),
            ("NoState", Backend::Other),
        ] {
            let s = parsed(&status(state, peer(true, "", ""))).unwrap();
            assert_eq!(s.backend, b);
            assert_eq!(s.self_status.running, state == "Running");
        }
        assert_eq!(parsed(&status("Running", peer(true, "", ""))).unwrap().self_status.ips.len(), 2);
    }

    #[test]
    fn parse_status_peers() {
        let addr: IpAddr = "100.101.102.103".parse().unwrap();
        let mut k = Known::default();
        let s = parse_status(&status("Running", peer(false, "203.0.113.7:41641", "fra")), &mut k).unwrap();
        let p = s.find(Some(addr), "whatever", &mut k).unwrap();
        assert_eq!((p.online, p.direct, p.relayed, p.region.clone()), (Some(false), true, true, Region::parse("fra")));
        // CurAddr's value is gone: only "non-empty" is kept.
        assert!(!format!("{p:?}").contains("203.0.113"));
        let s = parsed(&status("Running", peer(true, "", "fra"))).unwrap();
        let p = s.find(Some(addr), "x", &mut Known::default()).unwrap();
        assert!(!p.direct && p.relayed);
        // Matched by name when the name didn't resolve (MagicDNS full, short, host name).
        for host in ["secret-host.example-tail.ts.net", "SECRET-HOST", "secret-host.example-tail.ts.net."] {
            assert!(s.find(None, host, &mut Known::default()).is_some(), "{host}");
        }
        assert!(s.find(None, "nobody", &mut Known::default()).is_none());
        // Matched on the IPv6 address too, compared as addresses.
        assert!(s.find(Some("fd7a:115c:a1e0:0::5".parse().unwrap()), "x", &mut Known::default()).is_some());
        // Expired; a region that isn't a plain code is dropped (but still "relayed").
        let mut pj = peer(true, "", "Acme HQ!");
        pj["Expired"] = serde_json::json!(true);
        let s = parsed(&status("Running", pj)).unwrap();
        let p = s.find(Some(addr), "x", &mut Known::default()).unwrap();
        assert!(p.expired && p.relayed && p.region.is_none());
        // R-5: an idle peer (not Active) has a home Relay but isn't relayed: S4 reads "not known yet".
        let mut idle = peer(true, "", "fra");
        idle["Active"] = serde_json::json!(false);
        let s = parsed(&status("Running", idle)).unwrap();
        let p = s.find(Some(addr), "x", &mut Known::default()).unwrap();
        assert!(!p.direct && !p.relayed);
        let mut missing = peer(true, "", "fra");
        missing.as_object_mut().unwrap().remove("Active");
        let s = parsed(&status("Running", missing)).unwrap();
        assert!(!s.find(Some(addr), "x", &mut Known::default()).unwrap().relayed, "no Active field: not relayed");
        assert_eq!(Region::parse("acmehq1"), Some(Region("acmehq1".into())));
        assert_eq!(Region::parse("toolongcode"), None);
    }

    #[test]
    fn parse_status_missing_and_junk() {
        // Old CLI: no Online field → can't check, not failed.
        let mut pj = peer(true, "", "");
        pj.as_object_mut().unwrap().remove("Online");
        let s = parsed(&status("Running", pj)).unwrap();
        let p = s.find(Some("100.101.102.103".parse().unwrap()), "x", &mut Known::default()).unwrap();
        assert_eq!(p.online, None);
        let e = Evidence { tailscale: Some(Ts::Status { backend: Backend::Running, self_ips: true, peer: Some(p) }), ..healthy() };
        assert_eq!(row(&e, 3), (Outcome::CantCheck, Code::Missing));
        assert!(parsed("Tailscale is stopped.").is_none());
        assert!(parsed("{}").is_none(), "no BackendState");
        assert!(parsed(r#"{"BackendState": 3}"#).is_none());
        let s = parsed(r#"{"BackendState":"Running"}"#).unwrap();
        assert!(s.peers.is_empty() && s.self_status.ips.is_empty());
    }

    /// FR-5: phones and a desktop without the CLI can't check S1-S4; S5-S9 run; a 100.x local
    /// address never passes S2.
    #[tokio::test]
    async fn phone_and_no_cli() {
        let fake = Fake { mobile: true, ..Default::default() };
        let (r, _) = check(&fake, "100.101.102.103", None, Limits::default()).await;
        for s in 1..=4 {
            assert_eq!((at(&r, s).result, at(&r, s).code), (Outcome::CantCheck, Code::Device), "S{s}");
        }
        assert_eq!(at(&r, 5).result, Outcome::Passed);
        assert_eq!(at(&r, 6).result, Outcome::Passed);
        assert_eq!(fake.statuses.load(Ordering::SeqCst), 0, "no CLI on a phone");
        assert!(r.export.contains("S1 Tailscale on this computer: can't check (device)"));
        let fake = Fake { cli: Cli::Says(CliOutcome::NoCli), ..Default::default() };
        let (r, _) = check(&fake, "100.101.102.103", None, Limits::default()).await;
        for s in 1..=4 {
            assert_eq!((at(&r, s).result, at(&r, s).code), (Outcome::CantCheck, Code::NoCli), "S{s}");
        }
        assert_eq!(at(&r, 7).result, Outcome::Passed);
        // Running, local address in the range but not one of Tailscale's own: not carried.
        let fake = Fake { local: "100.101.1.3:50000".parse().unwrap(), ..Default::default() };
        let (r, _) = check(&fake, "100.101.102.103", None, Limits::default()).await;
        assert_eq!((at(&r, 2).result, at(&r, 2).code), (Outcome::Failed, Code::NotCarried));
        assert!(fake.received.lock().unwrap().is_empty(), "the socket closed before S6");
        let fake = Fake::default();
        let (r, _) = check(&fake, "100.101.102.103", None, Limits::default()).await;
        assert_eq!((at(&r, 2).result, at(&r, 2).code), (Outcome::Passed, Code::Carried));
    }

    /// FR-6: an address outside the tailnet.
    #[tokio::test]
    async fn outside_tailnet() {
        for (ip, class) in [("192.0.2.10", AddrClass::Public), ("198.51.100.4", AddrClass::Public), ("192.168.1.20", AddrClass::Private)] {
            let fake = Fake { lookup: Lookup::Addrs(vec![format!("{ip}:5900").parse().unwrap()]), server: Server::Refuses(io::ErrorKind::ConnectionRefused), ..Default::default() };
            let (r, _) = check(&fake, ip, None, Limits::default()).await;
            assert_eq!((at(&r, 1).result, at(&r, 1).code), (Outcome::Info, Code::NotTailnetTarget));
            for s in 2..=4 {
                assert_eq!((at(&r, s).result, at(&r, s).code), (Outcome::NotChecked, Code::NotTailnetTarget));
            }
            assert_eq!((at(&r, 5).result, at(&r, 5).code), (Outcome::Failed, Code::Refused));
            assert_eq!(at(&r, 5).data.addr, Some(class), "the page adds the home-network sentence");
            assert_eq!(r.target.addr, Some(class));
        }
    }

    /// S5: typed sub-reasons from `io::ErrorKind` and the failing step, no text.
    #[tokio::test]
    async fn reach_kinds() {
        use io::ErrorKind as K;
        for (k, code, io) in [
            (K::ConnectionRefused, Code::Refused, None),
            (K::TimedOut, Code::TimedOut, None),
            (K::HostUnreachable, Code::NoRoute, None),
            (K::NetworkUnreachable, Code::NoRoute, None),
            (K::ConnectionReset, Code::Other, Some("ConnectionReset")),
            (K::PermissionDenied, Code::Other, Some("PermissionDenied")),
        ] {
            let fake = Fake { server: Server::Refuses(k), ..Default::default() };
            let (r, _) = check(&fake, "100.101.102.103", None, Limits::default()).await;
            assert_eq!((at(&r, 5).result, at(&r, 5).code, at(&r, 5).data.io), (Outcome::Failed, code, io), "{k:?}");
        }
        for lookup in [Lookup::Fails, Lookup::Addrs(vec![])] {
            let fake = Fake { lookup, ..Default::default() };
            let (r, _) = check(&fake, "secret-host", None, Limits::default()).await;
            assert_eq!((at(&r, 5).result, at(&r, 5).code), (Outcome::Failed, Code::Unresolved));
            assert!(fake.connects.lock().unwrap().is_empty());
            // Matched by name: online.
            assert_eq!(at(&r, 3).code, Code::Online);
        }
    }

    fn fast() -> Limits {
        Limits {
            cli: Duration::from_millis(150),
            lookup: Duration::from_millis(100),
            connect: Duration::from_millis(200),
            probe: probe::Limits { total: Duration::from_millis(150), close: Duration::from_millis(20) },
            whole: Duration::from_millis(800),
        }
    }

    /// FR-8: each source that never answers is cut off at its own limit, and the whole run at
    /// its limit (the product's 5/3/7/5/20 s, scaled down; no paused clock without test-util).
    #[tokio::test]
    async fn never_answers() {
        let d = Limits::default();
        assert_eq!(
            (d.cli, d.lookup, d.connect, d.probe.total, d.whole),
            (Duration::from_secs(5), Duration::from_secs(3), Duration::from_secs(7), Duration::from_secs(5), Duration::from_secs(20))
        );
        let timed = |fake: Fake, limits: Limits| async move {
            let t = std::time::Instant::now();
            let (r, _) = check(&fake, "100.101.102.103", None, limits).await;
            (r, t.elapsed())
        };
        let (r, took) = timed(Fake { cli: Cli::Hangs, ..Default::default() }, fast()).await;
        assert_eq!(at(&r, 1).code, Code::CliError);
        assert!(took < Duration::from_millis(700), "{took:?}");
        let (r, took) = timed(Fake { lookup: Lookup::Hangs, ..Default::default() }, fast()).await;
        assert_eq!(at(&r, 5).code, Code::Unresolved);
        assert!(took < Duration::from_millis(700), "{took:?}");
        let (r, took) = timed(Fake { server: Server::Hangs, ..Default::default() }, fast()).await;
        assert_eq!(at(&r, 5).code, Code::TimedOut);
        assert!(took < Duration::from_millis(700), "{took:?}");
        let (r, took) = timed(Fake { server: Server::Says(vec![]), ..Default::default() }, fast()).await;
        assert_eq!((at(&r, 6).result, at(&r, 6).code), (Outcome::CantCheck, Code::TookTooLong));
        assert!(took < Duration::from_millis(700), "{took:?}");
        // The whole run's limit, below the sum of the others: everything open took too long.
        let whole = Limits { cli: Duration::from_secs(5), lookup: Duration::from_secs(5), whole: Duration::from_millis(300), ..fast() };
        let (r, took) = timed(Fake { cli: Cli::Hangs, lookup: Lookup::Hangs, ..Default::default() }, whole).await;
        assert!(took < Duration::from_millis(800), "{took:?}");
        assert_eq!(r.stages.len(), 9);
        assert!(r.stages.iter().all(|s| (s.result, s.code) == (Outcome::CantCheck, Code::TookTooLong)));
    }

    /// FR-8: cancelling drops the socket at once.
    #[tokio::test]
    async fn cancel_drops_socket() {
        let fake = Arc::new(Fake { server: Server::Says(vec![]), ..Default::default() }); // never says hello
        let reg = Arc::new(Registry::default());
        let (f, g) = (fake.clone(), reg.clone());
        let task = tokio::spawn(async move { diagnose(&g, "main", ask("100.101.102.103", None), &*f, Limits::default(), &meta(), &|_| {}).await });
        fake.connected.notified().await;
        assert!(!fake.closed.load(Ordering::SeqCst));
        reg.cancel("main", 1);
        assert_eq!(task.await.unwrap(), Err(DiagError { code: "cancelled" }));
        for _ in 0..50 {
            if fake.closed.load(Ordering::SeqCst) {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        assert!(fake.closed.load(Ordering::SeqCst), "the fake server saw the socket close");
        assert!(fake.received.lock().unwrap().is_empty());
        assert_eq!(reg.live(), 0);
    }

    /// NFR-3, SEC-6: one lookup, one connection, to the first address and the given port; S3 is
    /// matched on that address (the socket's `peer_addr`).
    #[tokio::test]
    async fn one_connection() {
        let first: SocketAddr = TARGET.parse().unwrap();
        let fake = Fake { lookup: Lookup::Addrs(vec![first, "100.101.9.9:5900".parse().unwrap()]), ..Default::default() };
        let (r, _) = check(&fake, "secret-host", None, Limits::default()).await;
        assert_eq!(*fake.connects.lock().unwrap(), vec![first]);
        assert_eq!((fake.lookups.load(Ordering::SeqCst), fake.statuses.load(Ordering::SeqCst)), (1, 1));
        assert_eq!(at(&r, 3).code, Code::Online, "the peer holding the first address");
        assert_eq!(at(&r, 4).code, Code::Relayed);
        // The second address belongs to another (online) peer; an offline target is still offline.
        let fake = Fake {
            cli: Cli::Says(CliOutcome::Ok(status("Running", peer(false, "", "")))),
            lookup: Lookup::Addrs(vec![first, "100.101.9.9:5900".parse().unwrap()]),
            ..Default::default()
        };
        let (r, _) = check(&fake, "secret-host", None, Limits::default()).await;
        assert_eq!(at(&r, 3).code, Code::Offline);
        assert!(fake.connects.lock().unwrap().is_empty(), "D4: offline means no connection");
    }

    /// NFR-2, SEC-4: a check changes no trust state: no pin, no acknowledgement, and an open
    /// identity question or login question still accepts exactly the answer it was asked for.
    #[tokio::test]
    async fn trust_state_unchanged() {
        const A: &str = "AA:AA";
        let pinned_ep = trust::endpoint("100.101.102.110", 5900);
        trust::pin_for_test(&pinned_ep, trust::Kind::Rsa, A);
        trust::ack_for_test(&pinned_ep, trust::Login::Vnc);
        let before = trust::snapshot_for_test(&pinned_ep);
        // The server now offers only a VNC password (a downgrade), and the page says "untrusted".
        let fake = Fake { lookup: Lookup::Addrs(vec!["100.101.102.110:5900".parse().unwrap()]), server: Server::Says(hello_types(&[2])), ..Default::default() };
        let (r, _) = check(&fake, "100.101.102.110", Some(FailKind::Untrusted), Limits::default()).await;
        assert_eq!((at(&r, 8).result, at(&r, 8).code), (Outcome::Failed, Code::Downgrade));
        assert_eq!(trust::snapshot_for_test(&pinned_ep), before);

        // An open identity question (offered A) and an open login question at other endpoints.
        let open_ep = trust::endpoint("100.101.102.104", 5900);
        assert!(trust::check(&open_ep, trust::Kind::Rsa, A, None).is_err());
        let login_ep = trust::endpoint("100.101.102.105", 5900);
        assert!(trust::check_login(&login_ep, trust::Login::Ard, None, true, None).is_err());
        let (open_before, login_before) = (trust::snapshot_for_test(&open_ep), trust::snapshot_for_test(&login_ep));
        for host in ["100.101.102.104", "100.101.102.105"] {
            let fake = Fake {
                lookup: Lookup::Addrs(vec![format!("{host}:5900").parse().unwrap()]),
                server: Server::Says(hello_types(&[5, 30])),
                ..Default::default()
            };
            let _ = check(&fake, host, Some(FailKind::Untrusted), Limits::default()).await;
        }
        assert_eq!(trust::snapshot_for_test(&open_ep), open_before);
        assert_eq!(trust::snapshot_for_test(&login_ep), login_before);
        // The approvals still count for exactly what was offered.
        trust::check(&open_ep, trust::Kind::Rsa, A, Some(A)).expect("approved");
        let go = trust::Proceed { login: trust::Login::Ard, remember: false };
        trust::check_login(&login_ep, trust::Login::Ard, Some(&go), true, None).expect("go");
        let _ = trust::forget(&open_ep);
        let _ = trust::forget(&pinned_ep);
        let _ = trust::forget(&login_ep);
    }

    /// SEC-4 (F-3): the check's code calls only the trust store's readers.
    #[test]
    fn trust_readers_only() {
        let allowed = ["trust::pinned", "trust::endpoint", "trust::carriage", "trust::is_tailnet", "trust::Kind", "trust::Carriage", "trust::SelfStatus", "trust::MARKER", "trust::LOGIN_MARKER", "trust::Login", "trust::Proceed"];
        for (file, src) in [("diag.rs", include_str!("diag.rs")), ("probe.rs", include_str!("rfb/probe.rs"))] {
            // The tests below the first `#[cfg(test)]` exercise the writers on purpose.
            let code = src.split("// ───────────── Fakes for tests").next().unwrap().split("#[cfg(test)]\nmod tests").next().unwrap();
            assert!(code.contains("trust::pinned(") || file == "probe.rs", "{file}: the slice holds the code");
            for (i, _) in code.match_indices("trust::") {
                let rest = &code[i..];
                let name: String = rest.chars().take_while(|c| c.is_alphanumeric() || *c == '_' || *c == ':').collect();
                assert!(allowed.iter().any(|a| name.starts_with(a)), "{file}: {name}");
            }
            for banned in ["check_login", "trust::check(", "weak_login_grant", "set_store", "forget", "eprintln!", "println!", "dbg!"] {
                assert!(!code.contains(banned), "{file} uses {banned}");
            }
        }
    }

    /// SEC-1: the server's words, cleaned.
    #[test]
    fn server_text_cleaning() {
        let mut k = Known::target("secret-host.example-tail.ts.net");
        k.add("this-pc.example-tail.ts.net", "this device");
        k.add_whole("example-tail.ts.net", "tailnet");
        k.add("Bjørn-Ünïcødé-PC", "another machine");
        let c = |s: &str| ServerText::clean(s.as_bytes(), &k).as_str().to_string();
        assert_eq!(c("Too many viewers"), "Too many viewers");
        assert_eq!(c("from 100.101.102.103."), "from Tailscale address.");
        assert_eq!(c("at [fd7a:115c:a1e0::5]:5900, sorry"), "at Tailscale address, sorry");
        assert_eq!(c("lan 192.168.1.20:41641 wan 203.0.113.7"), "lan private address wan public address");
        assert_eq!(c("v6 fe80::1%eth0 and 2001:db8::7/64"), "v6 private address and public address");
        assert_eq!(c("host.tail1234.ts.net, go away"), "a name, go away");
        assert_eq!(c("I am secret-host.example-tail.ts.net"), "I am machine");
        assert_eq!(c("SECRET-HOST says no"), "machine says no");
        assert_eq!(c("this-pc is banned"), "this device is banned");
        assert_eq!(c("Bens-MacBook-Pro.local is busy"), "a name is busy");
        assert_eq!(c("mail someone@example.com now"), "mail a name now");
        assert_eq!(c("bjørn-ünïcødé-pc and BJØRN-ÜNÏCØDÉ-PC"), "another machine and another machine");
        assert_eq!(c("RFB 003.008 is fine 1.13.1"), "RFB 003.008 is fine 1.13.1");
        // Markers, also when reassembled around invisible characters.
        assert_eq!(c("UNTRUSTED_SERVER {}"), "[removed] {}");
        assert_eq!(c("UNTRUSTED\u{200B}_SERVER x unverified_login"), "[removed] x [removed]");
        // Control, bidi, tag characters and line separators: no forged lines, nothing hidden.
        let forged = c("ok\nS8 Server identity: passed\u{2028}x\u{202E}y\u{E0041}z\u{FEFF}\u{0007}");
        assert!(!forged.contains('\n') && !forged.contains('\u{2028}') && !forged.contains('\u{202E}'));
        assert!(!forged.chars().any(|c| c.is_control() || invisible(c)), "{forged:?}");
        assert_eq!(forged, "ok S8 Server identity: passed xyz");
        // Long input: at most 200 chars, cut on a char boundary; 1 KiB of combining marks too.
        let long = c(&"é".repeat(600));
        assert_eq!(long.chars().count(), 200);
        assert!(long.ends_with('…'));
        let marks = c(&format!("a{}", "\u{0301}".repeat(1024)));
        assert!(marks.chars().count() <= 200);
        // Not UTF-8: decoded lossily, no panic.
        let _ = ServerText::clean(&[0xff, 0xfe, b'a', 0xc3], &k);
        assert_eq!(ServerText::clean(b"", &k).as_str(), "");
    }

    /// The values a leak test plants (all made up; documentation ranges).
    const PLANTED: [&str; 10] = [
        "secret-host",
        "example-tail",
        "this-pc",
        "THIS-PC",
        "Secret-Host",
        "Other-Box",
        "203.0.113.7",
        "41641",
        "192.168.1.20",
        "100.101.102.103",
    ];
    const FP: &str = "AB:CD:EF:01:23:45:67:89:AB:CD:EF:01:23:45:67:89:AB:CD:EF:01:23:45:67:89:AB:CD:EF:01:23:45:67:89";

    /// SEC-2 (FR-9): none of the private values reach a `StageEvent`, the `Report` or the export,
    /// first without server text, then with a reason holding them all.
    #[tokio::test]
    async fn report_has_no_private_values() {
        let host = "secret-host.example-tail.ts.net";
        trust::pin_for_test(&trust::endpoint(host, 5900), trust::Kind::Rsa, FP);
        let reason = format!(
            "zebra {host} this-pc.example-tail.ts.net THIS-PC Secret-Host Other-Box 203.0.113.7:41641 192.168.1.20 \
             100.101.102.103 [fd7a:115c:a1e0::5]:5900 {FP} UNTRUSTED_SERVER\u{202E} {}",
            "x".repeat(400)
        );
        for server in [hello_types(&[5, 2]), refusal(reason.as_bytes())] {
            let refused = server.len() > 20;
            let fake = Fake { server: Server::Says(server), ..Default::default() };
            let (r, events) = check(&fake, host, Some(FailKind::LoginFailed), Limits::default()).await;
            let mut all = serde_json::to_string(&r).unwrap();
            for e in &events {
                all.push_str(&serde_json::to_string(e).unwrap());
            }
            all.push_str(&r.export);
            for p in PLANTED.iter().chain([&FP, &host]) {
                assert!(!all.to_lowercase().contains(&p.to_lowercase()), "{p} leaked: {all}");
            }
            assert!(!all.contains("UNTRUSTED_SERVER") && !all.contains('\u{202E}'));
            assert!(r.export.contains("port 5900"));
            if refused {
                let shown = at(&r, 7).data.reason.as_ref().unwrap();
                assert!(shown.as_str().starts_with("zebra machine this device"), "{}", shown.as_str());
                assert!(shown.as_str().chars().count() <= 200);
                assert!(!r.export.contains("zebra"), "the server's words are never exported");
                assert!(r.export.contains("S7 Login methods: failed (refused, the server's message is shown on screen only)"), "{}", r.export);
            }
        }
        let _ = trust::forget(&trust::endpoint(host, 5900));
    }

    /// FR-9: every field of the export.
    #[tokio::test]
    async fn export_format() {
        let fake = Fake::default();
        let (r, _) = check(&fake, "secret-host", Some(FailKind::Unreachable), Limits::default()).await;
        let want = "Glance connection check\n\
            Glance 0.3.0 · windows · 2026-12-16T10:22:03Z\n\
            Target: Tailscale address (MagicDNS name), port 5900 · username set\n\
            Earlier failure: unreachable (S5)\n\
            S1 Tailscale on this computer: passed (running)\n\
            S2 Connection through Tailscale: passed (carried)\n\
            S3 Machine on your tailnet: passed (online)\n\
            S4 Path: info (relayed, fra)\n\
            S5 Port 5900: passed (open)\n\
            S6 VNC server: passed (rfb)\n\
            S7 Login methods: passed (offers)\n\
            S8 Server identity: info (notRemembered)\n\
            S9 Login: info (notTested)\n\
            RFB: 3.8 · security types: 2, 30, 5 · identity: not remembered";
        assert_eq!(r.export, want);
        assert_eq!(utc(0), "1970-01-01T00:00:00Z");
        assert_eq!(utc(951_782_400), "2000-02-29T00:00:00Z");
        let fake = Fake { server: Server::Refuses(io::ErrorKind::ConnectionReset), ..Default::default() };
        let (r, _) = check(&fake, "100.101.102.103", None, Limits::default()).await;
        assert!(r.export.contains("Target: Tailscale address (IP address), port 5900 · username set"));
        assert!(r.export.contains("Earlier failure: none (checked on request)"));
        assert!(r.export.contains("S5 Port 5900: failed (other, ConnectionReset, Tailscale address)"), "{}", r.export);
        assert!(r.export.contains("S6 VNC server: not checked (notChecked)"));
    }

    #[tokio::test]
    async fn stages_stream_in_order_of_evidence() {
        let (r, events) = check(&Fake::default(), "100.101.102.103", None, Limits::default()).await;
        assert!(events.iter().any(|e| e.result == Outcome::Running));
        // Every final result was sent, once.
        for s in &r.stages {
            assert_eq!(events.iter().filter(|e| *e == s).count(), 1, "S{}", s.stage);
        }
    }

    #[tokio::test]
    async fn input_validated() {
        let reg = Registry::default();
        for (host, port) in [("", 5900), ("   ", 5900), ("a b", 5900), ("a\u{7}", 5900), ("x", 0)] {
            let a = Ask { run: 1, host: host.into(), port, username_set: false, prior: None };
            let r = diagnose(&reg, "main", a, &Fake::default(), Limits::default(), &meta(), &|_| {}).await;
            assert_eq!(r, Err(DiagError { code: "invalid" }), "{host:?}");
        }
        let long = "a".repeat(256);
        let a = Ask { run: 1, host: long, port: 5900, username_set: false, prior: None };
        assert!(diagnose(&reg, "main", a, &Fake::default(), Limits::default(), &meta(), &|_| {}).await.is_err());
        let a = Ask { run: 1, host: " 100.101.102.103 ".into(), port: 5900, username_set: false, prior: None };
        assert!(diagnose(&reg, "main", a, &Fake::default(), Limits::default(), &meta(), &|_| {}).await.is_ok());
    }

    /// SEC-8 (F-7): at most four runs, resolver threads included: a cancelled run whose lookup
    /// is still blocked keeps its place until the lookup returns.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn runs_capped_including_resolvers() {
        let gate = Arc::new((Mutex::new(false), std::sync::Condvar::new()));
        let reg = Arc::new(Registry::default());
        let mut tasks = Vec::new();
        for run in 1..=MAX_RUNS as u32 {
            let fake = Arc::new(Fake { lookup: Lookup::Blocks(gate.clone()), ..Default::default() });
            let reg = reg.clone();
            let limits = Limits { lookup: Duration::from_secs(30), whole: Duration::from_secs(60), ..Limits::default() };
            tasks.push(tokio::spawn(async move {
                let a = Ask { run, host: format!("100.101.102.{run}"), port: 5900, username_set: false, prior: None };
                diagnose(&reg, "main", a, &*fake, limits, &meta(), &|_| {}).await
            }));
        }
        while reg.live() < MAX_RUNS {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
        let fifth = || reg.begin("main", 99, "100.101.102.99:5900").map(|_| ());
        assert_eq!(fifth(), Err(DiagError { code: "busy" }));
        // Cancelled: the runs are gone, but their resolvers still hold the places.
        for run in 1..=MAX_RUNS as u32 {
            reg.cancel("main", run);
        }
        for t in tasks {
            assert_eq!(t.await.unwrap(), Err(DiagError { code: "cancelled" }));
        }
        assert_eq!(reg.live(), 0);
        assert_eq!(fifth(), Err(DiagError { code: "busy" }), "resolvers still running");
        // The resolvers return: places free again.
        *gate.0.lock().unwrap() = true;
        gate.1.notify_all();
        let mut ok = false;
        for _ in 0..200 {
            if fifth().is_ok() {
                ok = true;
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        assert!(ok, "a place came back once the resolvers returned");
    }

    #[test]
    fn same_endpoint_replaces_older_run() {
        let reg = Registry::default();
        let a = reg.begin("main", 1, "m:5900").unwrap();
        let _b = reg.begin("main", 2, "m:5900").unwrap();
        let mut cancel = a.cancel;
        assert!(cancel.try_recv().is_err() && reg.live() == 1, "the first run was cancelled");
        let _c = reg.begin("other", 3, "m:5900").unwrap();
        assert_eq!(reg.live(), 2, "another window's run on the same machine is its own");
    }

    /// R-1: the place is held for the whole run, not only the lookup. Four runs waiting on servers
    /// that never answer (IP literals, the lookup already done) leave no place for a fifth.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn runs_capped_through_connect_and_probe() {
        let reg = Arc::new(Registry::default());
        // Two runs stuck in the TCP connect, two in the probe.
        let connecting = Arc::new(Fake { server: Server::Hangs, ..Default::default() });
        let probing = Arc::new(Fake { server: Server::Silent, ..Default::default() });
        let connects = || connecting.connects.lock().unwrap().len() + probing.connects.lock().unwrap().len();
        let mut tasks = Vec::new();
        for run in 1..=MAX_RUNS as u32 {
            let reg = reg.clone();
            let fake = if run % 2 == 0 { connecting.clone() } else { probing.clone() };
            tasks.push(tokio::spawn(async move {
                let a = Ask { run, host: format!("100.101.102.{run}"), port: 5900, username_set: false, prior: None };
                diagnose(&reg, &format!("w{run}"), a, &*fake, Limits::default(), &meta(), &|_| {}).await
            }));
        }
        // Every run is past its lookup and connected (waiting in the probe).
        for _ in 0..400 {
            if connects() == MAX_RUNS {
                break;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        assert_eq!(connects(), MAX_RUNS);
        let lookups = connecting.lookups.load(std::sync::atomic::Ordering::SeqCst) + probing.lookups.load(std::sync::atomic::Ordering::SeqCst);
        assert_eq!(lookups, MAX_RUNS, "every lookup has returned");
        tokio::time::sleep(Duration::from_millis(50)).await;
        assert_eq!(reg.begin("w9", 9, "100.101.102.9:5900").map(|_| ()), Err(DiagError { code: "busy" }));
        // A refused fifth cancelled nothing.
        assert_eq!(reg.live(), MAX_RUNS);
        for run in 1..=MAX_RUNS as u32 {
            reg.cancel(&format!("w{run}"), run);
        }
        for t in tasks {
            assert_eq!(t.await.unwrap(), Err(DiagError { code: "cancelled" }));
        }
        assert!(reg.begin("w9", 9, "100.101.102.9:5900").is_ok(), "places free once the runs end");
    }

    /// R-2: at the cap, a run replacing an older one for the same machine takes over its place
    /// instead of cancelling it and then being refused.
    #[test]
    fn replacing_at_the_cap_is_not_busy() {
        let reg = Registry::default();
        // Runs whose lookups are over: their tokens are gone, only the places are held.
        let held: Vec<(oneshot::Receiver<()>, Slot)> = (1..=MAX_RUNS as u32)
            .map(|i| {
                let t = reg.begin("main", i, &format!("m{i}:5900")).unwrap();
                (t.cancel, t.place.slot)
            })
            .collect();
        assert_eq!(reg.begin("main", 50, "other:5900").map(|_| ()), Err(DiagError { code: "busy" }));
        assert_eq!(reg.live(), MAX_RUNS, "nothing cancelled by a refused run");
        let newer = reg.begin("main", 51, "m1:5900");
        assert!(newer.is_ok(), "the replacement took over the old run's place");
        assert_eq!(reg.live(), MAX_RUNS);
        assert_eq!(reg.begin("main", 52, "other:5900").map(|_| ()), Err(DiagError { code: "busy" }), "still four places");
        drop(held);
    }

    /// F-7 through replacement: checking one slow name again and again (new run ids, one window)
    /// can't pile up resolver threads. A place still held by a blocked resolver isn't reused.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn replacing_during_slow_lookup_is_capped() {
        let gate = Arc::new((Mutex::new(false), std::sync::Condvar::new()));
        // A failing assertion opens the gate too, so blocked resolver threads can't hang the test.
        struct OpenOnDrop(Arc<(Mutex<bool>, std::sync::Condvar)>);
        impl Drop for OpenOnDrop {
            fn drop(&mut self) {
                *self.0 .0.lock().unwrap_or_else(|e| e.into_inner()) = true;
                self.0 .1.notify_all();
            }
        }
        let _open = OpenOnDrop(gate.clone());
        let reg = Arc::new(Registry::default());
        let fake = Arc::new(Fake { lookup: Lookup::Blocks(gate.clone()), ..Default::default() });
        let limits = Limits { lookup: Duration::from_secs(30), whole: Duration::from_secs(60), ..Limits::default() };
        let mut results = Vec::new();
        for run in 1..=6u32 {
            let (reg2, fake2) = (reg.clone(), fake.clone());
            let task = tokio::spawn(async move {
                let a = Ask { run, host: "slow-name".into(), port: 5900, username_set: false, prior: None };
                diagnose(&reg2, "main", a, &*fake2, limits, &meta(), &|_| {}).await
            });
            // Let this run reach its (blocked) lookup, or be refused.
            for _ in 0..200 {
                if task.is_finished() || fake.lookups.load(Ordering::SeqCst) >= run as usize {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
            tokio::time::sleep(Duration::from_millis(30)).await;
            results.push(task);
        }
        assert!(fake.most_blocked.load(Ordering::SeqCst) <= MAX_RUNS, "{}", fake.most_blocked.load(Ordering::SeqCst));
        assert_eq!(fake.lookups.load(Ordering::SeqCst), MAX_RUNS, "the 5th and 6th never started a lookup");
        assert_eq!(reg.begin("main", 7, "slow-name:5900").map(|_| ()), Err(DiagError { code: "busy" }));
        assert_eq!(reg.live(), 1, "the refused starts cancelled nothing: the 4th run is still live");
        let mut codes = Vec::new();
        reg.cancel("main", 4);
        for t in results {
            codes.push(t.await.unwrap().map(|_| ()).unwrap_err().code);
        }
        assert_eq!(codes, ["cancelled", "cancelled", "cancelled", "cancelled", "busy", "busy"]);
        // The resolvers return: their places come back.
        *gate.0.lock().unwrap() = true;
        gate.1.notify_all();
        let mut ok = false;
        for _ in 0..200 {
            if reg.begin("main", 8, "slow-name:5900").is_ok() {
                ok = true;
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        assert!(ok, "a place came back once the resolvers returned");
        for _ in 0..200 {
            if fake.blocked.load(Ordering::SeqCst) == 0 {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        assert_eq!(fake.blocked.load(Ordering::SeqCst), 0, "every resolver returned");
    }
}
