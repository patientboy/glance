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
fn load(path: &std::path::Path) -> Option<HashMap<String, Pin>> {
    match std::fs::read(path) {
        Ok(bytes) => match serde_json::from_slice(&bytes) {
            Ok(pins) => Some(pins),
            Err(e) => {
                eprintln!("{} is damaged ({e}); kept aside, every server will be confirmed again", path.display());
                let _ = std::fs::rename(path, path.with_extension("json.damaged"));
                Some(HashMap::new())
            }
        },
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Some(HashMap::new()),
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
    let Some(f) = &s.file else { return Ok(()) };
    if let Some(dir) = f.parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    let tmp = f.with_extension("json.tmp");
    let write = || -> std::io::Result<()> {
        use std::io::Write;
        let mut file = std::fs::File::create(&tmp)?;
        file.write_all(serde_json::to_string_pretty(&s.pins).unwrap_or_default().as_bytes())?;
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
pub fn forget(endpoint: &str) -> Result<(), String> {
    let mut s = store().lock().unwrap();
    if s.pins.remove(endpoint).is_some() {
        save(&s)?;
    }
    Ok(())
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
        assert_eq!(load(&file), Some(HashMap::new()));
        // Saved, then read back; the temporary file doesn't linger.
        let s = Store { pins: HashMap::from([("x:1".into(), pin(Kind::Tls, A))]), offered: HashMap::new(), file: Some(file.clone()) };
        save(&s).unwrap();
        assert_eq!(load(&file), Some(s.pins.clone()));
        assert!(!file.with_extension("json.tmp").exists());
        // Damaged (not even UTF-8): trusts nothing, and is kept aside rather than lost.
        std::fs::write(&file, b"\xff{ not json").unwrap();
        assert_eq!(load(&file), Some(HashMap::new()));
        assert!(!file.exists() && file.with_extension("json.damaged").exists());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn fingerprints_look_like_openssl() {
        let fp = fingerprint(b"abc");
        assert_eq!(fp.len(), 32 * 3 - 1);
        assert!(fp.starts_with("BA:78:16:BF"));
    }
}
