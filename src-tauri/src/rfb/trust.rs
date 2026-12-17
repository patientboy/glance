//! Server identity for encrypted logins (trust on first use, like SSH).
//!
//! VeNCrypt servers present a TLS certificate and RSA-AES servers an RSA key, and home servers
//! make their own, so there is no authority to check them against. Instead Glance remembers the
//! identity a server showed the first time (after the person has confirmed it) and refuses to
//! continue if it ever changes, until the person approves the new one. Nothing that depends on
//! the password is sent before this check passes.
//!
//! Tailscale already proves which *machine* is at a tailnet address; this proves which *VNC
//! server* is answering, which matters for addresses outside the tailnet and for anything on the
//! machine that could stand in for the real server.

use std::collections::HashMap;
use std::fmt;
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

/// What kind of identity a server showed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    /// The TLS certificate of a VeNCrypt X.509 server (SHA-256 of the DER certificate, the same
    /// value as `openssl x509 -noout -fingerprint -sha256`).
    Tls,
    /// The RSA public key of an RSA-AES server (SHA-256 of its key message).
    Rsa,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pin {
    pub kind: Kind,
    pub sha256: String,
    /// Seconds since 1970 when the person first trusted it.
    #[serde(default)]
    pub since: u64,
}

/// The server can't be trusted yet. Carried to the app inside the connection error, after the
/// marker, so the app can ask the person and try again with `trust` set to `fingerprint`.
#[derive(Debug, Serialize)]
pub struct Untrusted {
    pub endpoint: String,
    pub kind: Kind,
    pub fingerprint: String,
    /// Set when this server showed a different identity before.
    pub previous: Option<String>,
}

pub const MARKER: &str = "UNTRUSTED_SERVER ";

impl fmt::Display for Untrusted {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{MARKER}{}", serde_json::to_string(self).unwrap_or_default())
    }
}

impl std::error::Error for Untrusted {}

/// "AB:CD:…" (32 bytes, upper-case hex, colons), as `openssl` prints fingerprints.
pub fn fingerprint(bytes: &[u8]) -> String {
    Sha256::digest(bytes).iter().map(|b| format!("{b:02X}")).collect::<Vec<_>>().join(":")
}

pub fn endpoint(host: &str, port: u16) -> String {
    format!("{}:{port}", host.trim().trim_end_matches('.').to_ascii_lowercase())
}

#[derive(Debug, PartialEq, Eq)]
pub enum Decision {
    /// Same identity as before.
    Known,
    /// Not seen before (or changed), and the person approved exactly this one: remember it.
    Approved,
    /// Not seen before, not approved yet.
    Unknown,
    /// Different from the one remembered, not approved yet.
    Changed { previous: String },
}

/// The rule, on its own so it can be tested. `approved` is the fingerprint the person just
/// confirmed (if any); an approval only counts for the exact fingerprint it was given for.
pub fn decide(known: Option<&Pin>, kind: Kind, fp: &str, approved: Option<&str>) -> Decision {
    let same = |a: &str, b: &str| a.eq_ignore_ascii_case(b);
    match known {
        Some(pin) if pin.kind == kind && same(&pin.sha256, fp) => Decision::Known,
        _ if approved.is_some_and(|a| same(a, fp)) => Decision::Approved,
        Some(pin) => Decision::Changed { previous: pin.sha256.clone() },
        None => Decision::Unknown,
    }
}

#[derive(Default)]
struct Store {
    pins: HashMap<String, Pin>,
    /// The identity each endpoint last showed that wasn't trusted. An approval only counts for
    /// what Glance itself saw and showed the person, never for a fingerprint the app (or text a
    /// server sent) made up.
    offered: HashMap<String, String>,
    file: Option<PathBuf>,
    /// Logins without server identity the person chose to stop being warned about, per endpoint.
    /// Kept in their own file so they can never disturb the pins.
    acks: HashMap<String, HashMap<Login, u64>>,
    acks_file: Option<PathBuf>,
    /// The unverified login each endpoint was last seen asking for (see `offered`).
    offered_login: HashMap<String, Login>,
}

fn store() -> &'static Mutex<Store> {
    static S: OnceLock<Mutex<Store>> = OnceLock::new();
    S.get_or_init(Default::default)
}

/// Where trusted identities are kept (the app data folder). Until this is called (tests), they
/// are kept in memory only.
pub fn set_store(path: PathBuf) {
    let loaded = load(&path);
    let mut s = store().lock().unwrap();
    if let Some(pins) = loaded {
        s.pins = pins;
        s.file = Some(path);
    }
}

/// Reads the file. `None` when it exists but can't be read (locked by a sync tool or
/// antivirus, permissions): then it mustn't be overwritten, and identities approved now are
/// remembered only until Glance quits. A damaged file never trusts anything: it's kept aside
/// and every server is confirmed again.
fn load<T: serde::de::DeserializeOwned + Default>(path: &std::path::Path) -> Option<T> {
    match std::fs::read(path) {
        Ok(bytes) => match serde_json::from_slice(&bytes) {
            Ok(pins) => Some(pins),
            Err(e) => {
                eprintln!("{} is damaged ({e}); kept aside and treated as empty", path.display());
                let _ = std::fs::rename(path, path.with_extension("json.damaged"));
                Some(T::default())
            }
        },
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Some(T::default()),
        Err(e) => {
            eprintln!("Couldn't read {} ({e}); approvals won't be saved this time", path.display());
            None
        }
    }
}

/// The kind of identity a server proved before, if any: a server that did must keep doing so.
pub fn pinned(endpoint: &str) -> Option<Kind> {
    store().lock().unwrap().pins.get(endpoint).map(|p| p.kind)
}

fn save(s: &Store) -> Result<(), String> {
    match &s.file {
        Some(f) => save_map(f, &s.pins),
        None => Ok(()),
    }
}

/// Writes one map to one file: to a temporary file, synced, then renamed over the old one.
fn save_map<T: Serialize>(f: &std::path::Path, map: &T) -> Result<(), String> {
    if let Some(dir) = f.parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    let tmp = f.with_extension("json.tmp");
    let write = || -> std::io::Result<()> {
        use std::io::Write;
        let mut file = std::fs::File::create(&tmp)?;
        file.write_all(serde_json::to_string_pretty(map).unwrap_or_default().as_bytes())?;
        file.sync_all() // on disk before it replaces the old file, so a crash can't leave it empty
    };
    write().map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, f).map_err(|e| e.to_string())
}

/// Checks a server's identity; remembers it when the person has just approved it.
pub fn check(endpoint: &str, kind: Kind, fp: &str, approved: Option<&str>) -> anyhow::Result<()> {
    let mut s = store().lock().unwrap();
    let untrusted = |previous| Untrusted { endpoint: endpoint.into(), kind, fingerprint: fp.into(), previous };
    // Only an approval of the identity this endpoint was last seen offering counts.
    let approved = approved.filter(|a| s.offered.get(endpoint).is_some_and(|o| o.eq_ignore_ascii_case(a)));
    match decide(s.pins.get(endpoint), kind, fp, approved) {
        Decision::Known => Ok(()),
        Decision::Unknown => {
            s.offered.insert(endpoint.into(), fp.into());
            Err(untrusted(None).into())
        }
        Decision::Changed { previous } => {
            s.offered.insert(endpoint.into(), fp.into());
            Err(untrusted(Some(previous)).into())
        }
        Decision::Approved => {
            s.offered.remove(endpoint);
            let since = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
            s.pins.insert(endpoint.into(), Pin { kind, sha256: fp.into(), since });
            // The person approved it, so this connection goes ahead even if it can't be written
            // down; it is remembered until Glance quits.
            if let Err(e) = save(&s) {
                eprintln!("Couldn't save this server's identity: {e}");
            }
            Ok(())
        }
    }
}

/// Remembers an identity directly (tests of code that depends on a pinned server).
#[cfg(test)]
pub fn pin_for_test(endpoint: &str, kind: Kind, fp: &str) {
    store().lock().unwrap().pins.insert(endpoint.into(), Pin { kind, sha256: fp.into(), since: 0 });
}

/// Forgets a server's identity, so the next connection asks again.
/// Also forgets a "don't warn me again" for logins without identity, and anything offered.
pub fn forget(endpoint: &str) -> Result<(), String> {
    forget_in(&mut store().lock().unwrap(), endpoint)
}

fn forget_in(s: &mut Store, endpoint: &str) -> Result<(), String> {
    // Everything is forgotten first, so a file that can't be written doesn't leave any of it in
    // force for this run.
    s.offered.remove(endpoint);
    s.offered_login.remove(endpoint);
    let had_pin = s.pins.remove(endpoint).is_some();
    let had_ack = s.acks.remove(endpoint).is_some();
    let pins = if had_pin { save(s) } else { Ok(()) };
    let acks = match (&s.acks_file, had_ack) {
        (Some(f), true) => save_map(f, &s.acks),
        _ => Ok(()),
    };
    pins.and(acks)
}

// ───────── Logins without server identity (Apple's, VNC password) ─────────
//
// These logins give no way to check which server answers: Apple's sends the macOS username and
// password to whoever answers (anonymous Diffie-Hellman), a VNC password response can be cracked
// offline. Glance warns before sending one to a server that hasn't proved an identity, and sends
// it only once the person has chosen to (once, or for good on a Tailscale address).

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Login {
    /// Apple Remote Desktop / macOS Screen Sharing (security type 30).
    Ard,
    /// VNC password (security type 2).
    Vnc,
}

/// The person's answer to the warning, sent back with the next connection attempt.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct Proceed {
    pub login: Login,
    #[serde(default)]
    pub remember: bool,
}

/// The server wants a login without identity: carried to the app at the start of the error.
#[derive(Debug, Serialize)]
pub struct Unverified {
    pub endpoint: String,
    pub login: Login,
    /// Whether "don't warn me again" may be offered: only for Tailscale addresses, where
    /// Tailscale itself proves which machine answers.
    pub can_remember: bool,
}

pub const LOGIN_MARKER: &str = "UNVERIFIED_LOGIN ";

impl fmt::Display for Unverified {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{LOGIN_MARKER}{}", serde_json::to_string(self).unwrap_or_default())
    }
}

impl std::error::Error for Unverified {}

#[derive(Debug, PartialEq, Eq)]
pub enum LoginDecision {
    Go,
    GoAndRemember,
    Ask,
}

/// The rule, on its own so it can be tested. An answer only counts for the login Glance itself
/// offered for this endpoint, and only for that kind. `resumed`: an automatic reconnect reusing
/// this tab's earlier "Connect anyway" for the same login, on a socket Tailscale is confirmed to
/// carry (the caller decides); it goes, and never remembers anything.
pub fn decide_login(acked: bool, login: Login, offered: Option<Login>, p: Option<&Proceed>, resumed: bool) -> LoginDecision {
    match p {
        _ if acked || resumed => LoginDecision::Go,
        Some(p) if p.login == login && offered == Some(login) => {
            if p.remember {
                LoginDecision::GoAndRemember
            } else {
                LoginDecision::Go
            }
        }
        _ => LoginDecision::Ask,
    }
}

/// Permission to send one login without identity. Only `check_login` makes one, and the
/// handshake refuses to send such a login without it.
#[derive(Debug)]
pub struct LoginGrant {
    login: Login,
    /// Granted by the person's explicit answer for this connection (not a remembered choice
    /// and not a reuse): what a later automatic reconnect of the same tab may reuse.
    once: bool,
}

impl LoginGrant {
    pub fn login(&self) -> Login {
        self.login
    }
    pub fn once(&self) -> bool {
        self.once
    }
}

// ───────── Does Tailscale carry this socket? (automatic reconnects, Q1) ─────────

/// The two things Glance reads from `tailscale status --json` about this computer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SelfStatus {
    /// `BackendState` is `Running`.
    pub running: bool,
    /// `Self.TailscaleIPs`, parsed; entries that don't parse are left out.
    pub ips: Vec<std::net::IpAddr>,
}

/// Parses `tailscale status --json`. `None` when it isn't what Glance expects (fails closed:
/// the caller treats that as "can't tell").
pub fn parse_self_status(json: &str) -> Option<SelfStatus> {
    let v: serde_json::Value = serde_json::from_str(json).ok()?;
    let state = v.get("BackendState")?.as_str()?;
    let running = state == "Running";
    let ips = match v.get("Self").and_then(|s| s.get("TailscaleIPs")) {
        Some(serde_json::Value::Array(a)) => a.iter().filter_map(|x| x.as_str()?.trim().parse().ok()).collect(),
        Some(serde_json::Value::Null) | None if !running => Vec::new(),
        _ => return None,
    };
    Some(SelfStatus { running, ips })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Carriage {
    /// Tailscale says it is running and this socket's local address is one of its own.
    Confirmed,
    /// Tailscale demonstrably doesn't carry it (stopped, or the socket left from another address).
    NotCarried,
    /// Can't be told (no CLI, an error, a phone).
    Unknown,
}

/// Whether Tailscale carries a socket from `local` to `peer`. Only asked when `peer` is in
/// Tailscale's ranges. Addresses are compared as parsed IPs in canonical form (an IPv4-mapped
/// IPv6 local address is its IPv4 address), never as text.
pub fn carriage(peer: std::net::IpAddr, local: std::net::IpAddr, status: Option<&SelfStatus>, mobile: bool) -> Carriage {
    if !is_tailnet(peer) {
        return Carriage::Unknown;
    }
    if mobile {
        // A phone has no CLI; an address in the range may as well be a carrier's CGNAT.
        return if is_tailnet(local) { Carriage::Unknown } else { Carriage::NotCarried };
    }
    let Some(status) = status else { return Carriage::Unknown };
    if !status.running {
        return Carriage::NotCarried;
    }
    let local = local.to_canonical();
    if status.ips.iter().any(|ip| ip.to_canonical() == local) {
        Carriage::Confirmed
    } else {
        Carriage::NotCarried
    }
}

/// Whether an address is on a tailnet (Tailscale's CGNAT range or its IPv6 prefix).
pub fn is_tailnet(ip: std::net::IpAddr) -> bool {
    match ip {
        std::net::IpAddr::V4(v4) => {
            let o = v4.octets();
            o[0] == 100 && (o[1] & 0xC0) == 64
        }
        std::net::IpAddr::V6(v6) => {
            if let Some(v4) = v6.to_ipv4_mapped() {
                return is_tailnet(v4.into());
            }
            let s = v6.segments();
            s[0] == 0xfd7a && s[1] == 0x115c && s[2] == 0xa1e0
        }
    }
}

/// Before sending a login without identity: goes ahead if the person said so for this exact
/// endpoint and login (or chose not to be warned again), otherwise stops with the question.
/// `tailnet` is whether the connected address is a Tailscale one: only then can it be remembered.
/// On an automatic reconnect `tailnet` is set only when Tailscale is confirmed to carry the
/// socket, and `resume` is the login this tab's "Connect anyway" was given for (Rust's record).
pub fn check_login(endpoint: &str, login: Login, p: Option<&Proceed>, tailnet: bool, resume: Option<Login>) -> anyhow::Result<LoginGrant> {
    check_login_in(&mut store().lock().unwrap(), endpoint, login, p, tailnet, resume)
}

fn check_login_in(
    s: &mut Store,
    endpoint: &str,
    login: Login,
    p: Option<&Proceed>,
    tailnet: bool,
    resume: Option<Login>,
) -> anyhow::Result<LoginGrant> {
    // A remembered choice holds only while the address is a Tailscale one: the same name can
    // resolve elsewhere (Tailscale off, a local name answered by anyone on the network).
    let acked = tailnet && s.acks.get(endpoint).is_some_and(|m| m.contains_key(&login));
    let resumed = tailnet && resume == Some(login);
    match decide_login(acked, login, s.offered_login.get(endpoint).copied(), p, resumed) {
        LoginDecision::Ask => {
            s.offered_login.insert(endpoint.into(), login);
            Err(Unverified { endpoint: endpoint.into(), login, can_remember: tailnet }.into())
        }
        _ if acked || resumed => Ok(LoginGrant { login, once: false }),
        decision => {
            s.offered_login.remove(endpoint); // one answer, one login
            if decision == LoginDecision::GoAndRemember && tailnet {
                let since = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
                s.acks.entry(endpoint.into()).or_default().insert(login, since);
                if let Some(f) = s.acks_file.clone() {
                    // The person chose; if it can't be written down it lasts until Glance quits.
                    if let Err(e) = save_map(&f, &s.acks) {
                        eprintln!("Couldn't save the choice not to be warned again: {e}");
                    }
                }
            }
            Ok(LoginGrant { login, once: true })
        }
    }
}

/// Where "don't warn me again" choices are kept. Same rules as the pins' file.
pub fn set_ack_store(path: PathBuf) {
    let loaded = load(&path);
    let mut s = store().lock().unwrap();
    if let Some(acks) = loaded {
        s.acks = acks;
        s.acks_file = Some(path);
    }
}

/// Acknowledges a login directly (tests of code that sends one).
#[cfg(test)]
pub fn ack_for_test(endpoint: &str, login: Login) {
    store().lock().unwrap().acks.entry(endpoint.into()).or_default().insert(login, 0);
}

/// Everything the store holds for one endpoint, in memory: pin, offered identity, offered
/// login, acknowledgements (tests that something leaves trust state alone).
#[cfg(test)]
pub type Snapshot = (Option<Pin>, Option<String>, Option<Login>, Option<HashMap<Login, u64>>);

#[cfg(test)]
pub fn snapshot_for_test(endpoint: &str) -> Snapshot {
    let s = store().lock().unwrap();
    (s.pins.get(endpoint).cloned(), s.offered.get(endpoint).cloned(), s.offered_login.get(endpoint).copied(), s.acks.get(endpoint).cloned())
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: &str = "AA:BB";
    const B: &str = "CC:DD";

    fn pin(kind: Kind, fp: &str) -> Pin {
        Pin { kind, sha256: fp.into(), since: 0 }
    }

    #[test]
    fn decisions() {
        // Known server, same identity: carries on, case doesn't matter.
        assert_eq!(decide(Some(&pin(Kind::Tls, A)), Kind::Tls, "aa:bb", None), Decision::Known);
        // First time: ask.
        assert_eq!(decide(None, Kind::Tls, A, None), Decision::Unknown);
        // First time, approved for exactly this identity: remember it.
        assert_eq!(decide(None, Kind::Tls, A, Some(A)), Decision::Approved);
        // An approval given for some other identity doesn't count.
        assert_eq!(decide(None, Kind::Tls, A, Some(B)), Decision::Unknown);
        // Changed: blocked, and says what it was before.
        assert_eq!(decide(Some(&pin(Kind::Tls, A)), Kind::Tls, B, None), Decision::Changed { previous: A.into() });
        assert_eq!(decide(Some(&pin(Kind::Tls, A)), Kind::Tls, B, Some(A)), Decision::Changed { previous: A.into() });
        // Changed and the new one approved.
        assert_eq!(decide(Some(&pin(Kind::Tls, A)), Kind::Tls, B, Some(B)), Decision::Approved);
        // Same digest but a different kind of identity (the server switched login type) is a change.
        assert_eq!(decide(Some(&pin(Kind::Rsa, A)), Kind::Tls, A, None), Decision::Changed { previous: A.into() });
    }

    #[test]
    fn store_round_trip_and_error_format() {
        let ep = endpoint("Test-Trust.Example.", 5901);
        assert_eq!(ep, "test-trust.example:5901");
        let err = check(&ep, Kind::Rsa, A, None).unwrap_err().to_string();
        assert!(err.starts_with(MARKER));
        let json: serde_json::Value = serde_json::from_str(&err[MARKER.len()..]).unwrap();
        assert_eq!(json["fingerprint"], A);
        assert_eq!(json["kind"], "rsa");
        assert!(json["previous"].is_null());

        check(&ep, Kind::Rsa, A, Some(A)).unwrap();
        check(&ep, Kind::Rsa, A, None).unwrap();
        let err = check(&ep, Kind::Rsa, B, None).unwrap_err().to_string();
        let json: serde_json::Value = serde_json::from_str(&err[MARKER.len()..]).unwrap();
        assert_eq!(json["previous"], A);

        forget(&ep).unwrap();
        assert!(check(&ep, Kind::Rsa, A, None).is_err());
        assert_eq!(pinned(&ep), None);
    }

    #[test]
    fn approval_counts_only_for_what_glance_offered() {
        let ep = endpoint("offered.example", 5900);
        // Approving a fingerprint Glance never showed (made up by the app, or by text a server
        // sent) doesn't trust anything.
        assert!(check(&ep, Kind::Tls, A, Some(A)).unwrap_err().to_string().starts_with(MARKER));
        assert_eq!(pinned(&ep), None);
        // Now A has been offered: approving B still doesn't count, approving A does.
        assert!(check(&ep, Kind::Tls, A, Some(B)).is_err());
        check(&ep, Kind::Tls, A, Some(A)).unwrap();
        assert_eq!(pinned(&ep), Some(Kind::Tls));
        // Once used, the offer is gone: a later change has to be offered and approved again.
        assert!(check(&ep, Kind::Tls, B, Some(B)).is_err());
        check(&ep, Kind::Tls, B, Some(B)).unwrap();
        forget(&ep).unwrap();
    }

    #[test]
    fn the_file_round_trips_and_a_damaged_one_trusts_nothing() {
        let dir = std::env::temp_dir().join(format!("glance-trust-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("trusted-servers.json");

        // Missing: empty, and usable.
        assert_eq!(load::<HashMap<String, Pin>>(&file), Some(HashMap::new()));
        // Saved, then read back; the temporary file doesn't linger.
        let s = Store { pins: HashMap::from([("x:1".into(), pin(Kind::Tls, A))]), file: Some(file.clone()), ..Default::default() };
        save(&s).unwrap();
        assert_eq!(load::<HashMap<String, Pin>>(&file), Some(s.pins.clone()));
        assert!(!file.with_extension("json.tmp").exists());
        // Damaged (not even UTF-8): trusts nothing, and is kept aside rather than lost.
        std::fs::write(&file, b"\xff{ not json").unwrap();
        assert_eq!(load::<HashMap<String, Pin>>(&file), Some(HashMap::new()));
        assert!(!file.exists() && file.with_extension("json.damaged").exists());

        let _ = std::fs::remove_dir_all(&dir);
    }

    const ARD: Login = Login::Ard;
    const VNC: Login = Login::Vnc;
    fn go(login: Login, remember: bool) -> Proceed {
        Proceed { login, remember }
    }

    #[test]
    fn login_decisions() {
        use LoginDecision::*;
        assert_eq!(decide_login(true, ARD, None, None, false), Go, "acknowledged: no question");
        assert_eq!(decide_login(false, ARD, None, None, false), Ask);
        assert_eq!(decide_login(false, ARD, None, Some(&go(ARD, false)), false), Ask, "nothing was offered");
        assert_eq!(decide_login(false, ARD, Some(VNC), Some(&go(ARD, false)), false), Ask, "something else was offered");
        assert_eq!(decide_login(false, VNC, Some(ARD), Some(&go(ARD, false)), false), Ask, "the server switched login");
        assert_eq!(decide_login(false, ARD, Some(ARD), Some(&go(ARD, false)), false), Go);
        assert_eq!(decide_login(false, ARD, Some(ARD), Some(&go(ARD, true)), false), GoAndRemember);
    }

    #[test]
    fn login_approval_counts_only_for_what_glance_offered() {
        let (a, b) = (endpoint("login-a", 5900), endpoint("login-b", 5900));
        // An answer with no question, even with "remember", sends nothing and remembers nothing.
        assert!(check_login(&a, ARD, Some(&go(ARD, true)), true, None).is_err());
        assert!(!store().lock().unwrap().acks.contains_key(&a));
        // Offered Apple's at A: a VNC answer, or an answer at B, doesn't count.
        assert!(check_login(&a, ARD, Some(&go(VNC, false)), false, None).is_err());
        assert!(check_login(&b, ARD, Some(&go(ARD, false)), false, None).is_err());
        // The right answer goes once.
        assert_eq!(check_login(&a, ARD, Some(&go(ARD, false)), false, None).unwrap().login(), ARD);
        assert!(check_login(&a, ARD, Some(&go(ARD, false)), false, None).is_err(), "used up");
        // A question for another kind replaces the earlier one.
        assert!(check_login(&a, VNC, None, false, None).is_err());
        assert!(check_login(&a, ARD, Some(&go(ARD, false)), false, None).is_err());
    }

    #[test]
    fn remembering_only_on_tailscale_addresses() {
        let (lan, ts) = (endpoint("mac.local", 5900), endpoint("mac.tailnet", 5900));
        assert!(check_login(&lan, ARD, None, false, None).is_err());
        check_login(&lan, ARD, Some(&go(ARD, true)), false, None).unwrap();
        assert!(check_login(&lan, ARD, None, false, None).is_err(), "not remembered off the tailnet");

        let err = check_login(&ts, ARD, None, true, None).unwrap_err().to_string();
        let json: serde_json::Value = serde_json::from_str(&err[LOGIN_MARKER.len()..]).unwrap();
        assert_eq!(json["can_remember"], true);
        check_login(&ts, ARD, Some(&go(ARD, true)), true, None).unwrap();
        check_login(&ts, ARD, None, true, None).expect("remembered");
        // The same name off the tailnet (Tailscale off, answered by something on the network): asks.
        let err = check_login(&ts, ARD, None, false, None).unwrap_err().to_string();
        assert!(err.contains("\"can_remember\":false"), "{err}");
        assert!(check_login(&ts, VNC, None, true, None).is_err(), "only for that login");
        forget(&ts).unwrap();
        assert!(check_login(&ts, ARD, None, true, None).is_err(), "forgotten");
    }

    #[test]
    fn login_error_format() {
        let err = check_login(&endpoint("Fmt.Example", 5901), VNC, None, false, None).unwrap_err().to_string();
        assert!(err.starts_with(LOGIN_MARKER));
        let json: serde_json::Value = serde_json::from_str(&err[LOGIN_MARKER.len()..]).unwrap();
        let keys: Vec<_> = json.as_object().unwrap().keys().cloned().collect();
        assert_eq!(keys, ["can_remember", "endpoint", "login"]);
        assert_eq!(json["endpoint"], "fmt.example:5901");
        assert_eq!(json["login"], "vnc");
    }

    #[test]
    fn forget_clears_identity_and_acknowledgement() {
        let ep = endpoint("forget-all", 5900);
        pin_for_test(&ep, Kind::Tls, A);
        ack_for_test(&ep, VNC);
        assert!(check_login(&ep, ARD, None, true, None).is_err()); // leaves an offer
        forget(&ep).unwrap();
        let s = store().lock().unwrap();
        assert!(!s.pins.contains_key(&ep) && !s.acks.contains_key(&ep) && !s.offered_login.contains_key(&ep));
        drop(s);

        // When the pin file can't be written, forget reports it, but nothing stays in force.
        let dir = std::env::temp_dir().join(format!("glance-forget-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut s = Store { file: Some(dir.clone()), ..Default::default() }; // a folder, not a file
        s.pins.insert(ep.clone(), pin(Kind::Tls, A));
        s.acks.entry(ep.clone()).or_default().insert(VNC, 0);
        assert!(check_login_in(&mut s, &ep, ARD, None, true, None).is_err());
        assert!(forget_in(&mut s, &ep).is_err());
        assert!(!s.pins.contains_key(&ep) && !s.acks.contains_key(&ep) && !s.offered_login.contains_key(&ep));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn acknowledging_never_touches_the_pin_file() {
        let dir = std::env::temp_dir().join(format!("glance-acks-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (pins_file, acks_file) = (dir.join("trusted-servers.json"), dir.join("unverified-logins.json"));
        let s = Store {
            pins: HashMap::from([("x:1".into(), pin(Kind::Tls, A))]),
            file: Some(pins_file.clone()),
            acks: HashMap::from([("y:1".into(), HashMap::from([(ARD, 5)]))]),
            acks_file: Some(acks_file.clone()),
            ..Default::default()
        };
        save(&s).unwrap();
        let before = std::fs::read(&pins_file).unwrap();
        save_map(&acks_file, &s.acks).unwrap();
        assert_eq!(std::fs::read(&pins_file).unwrap(), before);

        // Through the real paths: remembering and forgetting a login never rewrites the pins.
        let mut s = s;
        let ep = "z:1";
        assert!(check_login_in(&mut s, ep, ARD, None, true, None).is_err());
        check_login_in(&mut s, ep, ARD, Some(&go(ARD, true)), true, None).unwrap();
        assert!(load::<HashMap<String, HashMap<Login, u64>>>(&acks_file).unwrap().contains_key(ep), "saved");
        forget_in(&mut s, ep).unwrap();
        assert!(!load::<HashMap<String, HashMap<Login, u64>>>(&acks_file).unwrap().contains_key(ep), "forgotten");
        assert_eq!(std::fs::read(&pins_file).unwrap(), before);
        // Each file reads back as its own shape; the pin file is still a plain map of pins.
        assert_eq!(load::<HashMap<String, Pin>>(&pins_file), Some(s.pins.clone()));
        assert_eq!(load::<HashMap<String, HashMap<Login, u64>>>(&acks_file), Some(s.acks.clone()));
        // A damaged acknowledgement file acknowledges nothing.
        std::fs::write(&acks_file, b"{ nope").unwrap();
        assert_eq!(load::<HashMap<String, HashMap<Login, u64>>>(&acks_file), Some(HashMap::new()));

        // An acknowledgement file that can't be written (a folder in its place) doesn't stop a
        // pin from being saved, nor the connection the person chose.
        s.acks_file = Some(dir.clone());
        assert!(check_login_in(&mut s, "w:1", VNC, None, true, None).is_err());
        check_login_in(&mut s, "w:1", VNC, Some(&go(VNC, true)), true, None).unwrap();
        s.pins.insert("new:1".into(), pin(Kind::Rsa, B));
        save(&s).unwrap();
        assert!(load::<HashMap<String, Pin>>(&pins_file).unwrap().contains_key("new:1"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn ip(s: &str) -> std::net::IpAddr {
        s.parse().unwrap()
    }

    /// SEC-1, SEC-10: only "Running" with this socket's local address among Tailscale's own
    /// addresses (compared as parsed IPs) confirms; everything else is not carried or unknown.
    #[test]
    fn carriage_rules() {
        use Carriage::*;
        let running = |ips: &[&str]| SelfStatus { running: true, ips: ips.iter().map(|s| ip(s)).collect() };
        let me = running(&["100.101.1.2", "fd7a:115c:a1e0::12"]);
        let peer = ip("100.70.0.9");
        // Confirmed: Running and local is one of Self.TailscaleIPs (IPv4, IPv6, IPv4-mapped).
        assert_eq!(carriage(peer, ip("100.101.1.2"), Some(&me), false), Confirmed);
        assert_eq!(carriage(ip("fd7a:115c:a1e0::5"), ip("fd7a:115c:a1e0::12"), Some(&me), false), Confirmed);
        assert_eq!(carriage(peer, ip("::ffff:100.101.1.2"), Some(&me), false), Confirmed, "mapped local address");
        // Peer in range, local on the LAN: Tailscale isn't carrying it.
        assert_eq!(carriage(peer, ip("192.168.1.20"), Some(&me), false), NotCarried);
        // Both in range, local not one of Tailscale's own (a hostile network handing out 100.x).
        assert_eq!(carriage(peer, ip("100.101.1.3"), Some(&me), false), NotCarried);
        // Stopped: not carried, whatever the addresses.
        let stopped = SelfStatus { running: false, ips: me.ips.clone() };
        assert_eq!(carriage(peer, ip("100.101.1.2"), Some(&stopped), false), NotCarried);
        // Empty list: not carried.
        assert_eq!(carriage(peer, ip("100.101.1.2"), Some(&running(&[])), false), NotCarried);
        // The CLI failed / is missing / timed out: can't tell.
        assert_eq!(carriage(peer, ip("100.101.1.2"), None, false), Unknown);
        // Phones: never confirmed.
        assert_eq!(carriage(peer, ip("100.101.1.2"), Some(&me), true), Unknown);
        assert_eq!(carriage(peer, ip("192.168.1.20"), None, true), NotCarried);
        // A peer outside the ranges isn't a Tailscale question at all.
        assert_eq!(carriage(ip("192.168.1.9"), ip("100.101.1.2"), Some(&me), false), Unknown);

        // Parsing: only real addresses count; look-alikes and prefixes don't.
        let json = |state: &str, ips: &str| format!(r#"{{"BackendState":"{state}","Self":{{"TailscaleIPs":{ips}}}}}"#);
        let st = parse_self_status(&json("Running", r#"["100.101.1.2x","100.101.1","not an ip","100.101.1.20"]"#)).unwrap();
        assert_eq!(st.ips, vec![ip("100.101.1.20")]);
        assert_eq!(carriage(peer, ip("100.101.1.2"), Some(&st), false), NotCarried, "prefix look-alike");
        let st = parse_self_status(&json("Running", r#"["100.101.1.2"]"#)).unwrap();
        assert_eq!(carriage(peer, ip("100.101.1.2"), Some(&st), false), Confirmed);
        assert!(!parse_self_status(&json("Stopped", "null")).unwrap().running);
        assert!(!parse_self_status(&json("NeedsLogin", "[]")).unwrap().running);
        assert_eq!(parse_self_status("Tailscale is stopped."), None, "not JSON");
        assert_eq!(parse_self_status(r#"{"Self":{"TailscaleIPs":["100.101.1.2"]}}"#), None, "no BackendState");
        assert_eq!(parse_self_status(r#"{"BackendState":"Running","Self":{}}"#), None, "running without addresses");
    }

    /// SEC-4: an automatic reuse of "Connect anyway" goes only on a confirmed Tailscale socket,
    /// only for the same login, and never remembers anything.
    #[test]
    fn resume_only_when_confirmed() {
        assert_eq!(decide_login(false, ARD, None, None, true), LoginDecision::Go);
        let ep = endpoint("resume-test", 5900);
        // Not confirmed (tailnet false): asks, whatever the record says.
        assert!(check_login(&ep, ARD, None, false, Some(ARD)).unwrap_err().to_string().starts_with(LOGIN_MARKER));
        // Confirmed, but the record is for another login: asks.
        assert!(check_login(&ep, VNC, None, true, Some(ARD)).is_err());
        // Confirmed and the same login: goes, as a reuse (not a new one-time answer).
        let g = check_login(&ep, ARD, None, true, Some(ARD)).unwrap();
        assert_eq!((g.login(), g.once()), (ARD, false));
        // Nothing was remembered: without the record it asks again.
        assert!(!store().lock().unwrap().acks.contains_key(&ep));
        assert!(check_login(&ep, ARD, None, true, None).is_err());
        // An explicit answer is a one-time grant.
        let g = check_login(&ep, ARD, Some(&go(ARD, false)), true, None).unwrap();
        assert!(g.once());
    }

    #[test]
    fn tailnet_addresses() {
        for ip in ["100.64.0.1", "100.101.102.103", "100.127.255.255", "fd7a:115c:a1e0::1", "::ffff:100.100.1.1"] {
            assert!(is_tailnet(ip.parse().unwrap()), "{ip}");
        }
        for ip in ["100.63.255.255", "100.128.0.1", "192.168.1.10", "10.0.0.1", "fd7a:115c:a1e1::1", "::1"] {
            assert!(!is_tailnet(ip.parse().unwrap()), "{ip}");
        }
    }

    #[test]
    fn fingerprints_look_like_openssl() {
        let fp = fingerprint(b"abc");
        assert_eq!(fp.len(), 32 * 3 - 1);
        assert!(fp.starts_with("BA:78:16:BF"));
    }
}
