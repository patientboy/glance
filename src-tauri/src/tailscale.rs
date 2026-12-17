//! Tailnet discovery via the local `tailscale status --json`.

use serde::Serialize;
use serde_json::Value;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Peer {
    pub name: String,
    pub dns_name: String,
    pub ip: String,
    pub os: String,
    pub online: bool,
    /// The peer's ACL tags (`tag:name`), allowlisted by `parse_tags`. Labels only: nothing
    /// uses them to decide access (WI-005).
    pub tags: Vec<String>,
}

fn tailscale_exe() -> String {
    let candidates: &[&str] = if cfg!(windows) {
        &[r"C:\Program Files\Tailscale\tailscale.exe"]
    } else if cfg!(target_os = "macos") {
        // The Mac App Store / standalone app bundles the CLI; Homebrew installs it on PATH.
        &[
            "/Applications/Tailscale.app/Contents/MacOS/Tailscale",
            "/opt/homebrew/bin/tailscale",
            "/usr/local/bin/tailscale",
        ]
    } else {
        &["/usr/bin/tailscale", "/usr/local/bin/tailscale"]
    };
    candidates
        .iter()
        .find(|p| std::path::Path::new(p).exists())
        .map(|p| p.to_string())
        .unwrap_or_else(|| "tailscale".to_string())
}

/// The CLI at one of its fixed install paths only (never one found on `PATH`, which anything
/// with write access there could stand in for: SEC review R-1).
fn tailscale_exe_fixed() -> Option<&'static str> {
    fixed_candidates().iter().copied().find(|p| std::path::Path::new(p).exists())
}

/// The fixed install paths, in order.
fn fixed_candidates() -> &'static [&'static str] {
    if cfg!(windows) {
        &[r"C:\Program Files\Tailscale\tailscale.exe"]
    } else if cfg!(target_os = "macos") {
        &[
            "/Applications/Tailscale.app/Contents/MacOS/Tailscale",
            "/opt/homebrew/bin/tailscale",
            "/usr/local/bin/tailscale",
        ]
    } else {
        &["/usr/bin/tailscale", "/usr/local/bin/tailscale"]
    }
}

/// The connection check's one CLI call (WI-004): full status, peers included. Fixed; nothing from
/// the webview or the network is ever added to it.
pub const STATUS_ARGS: [&str; 2] = ["status", "--json"];
/// More output than this is not believed (SEC-7).
pub const STATUS_CAP: usize = 8 << 20;

/// What the connection check's CLI call gave.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CliOutcome {
    /// No CLI at a fixed install path (or a phone).
    NoCli,
    /// It couldn't start, exited with an error, or said more than `STATUS_CAP`.
    Failed,
    TimedOut,
    Ok(String),
}

/// `tailscale status --json` from a fixed path, fixed arguments, no shell, no window. stdout is
/// read through `take(cap + 1)`; past the cap or the time limit the child is killed (and
/// `kill_on_drop` covers a cancelled check).
pub async fn status_full(limit: std::time::Duration) -> CliOutcome {
    if cfg!(any(target_os = "android", target_os = "ios")) {
        return CliOutcome::NoCli;
    }
    let Some(exe) = tailscale_exe_fixed() else { return CliOutcome::NoCli };
    let mut cmd = tokio::process::Command::new(exe);
    cmd.env("TAILSCALE_BE_CLI", "1").args(STATUS_ARGS).kill_on_drop(true);
    cmd.stdin(std::process::Stdio::null()).stderr(std::process::Stdio::null()).stdout(std::process::Stdio::piped());
    #[cfg(windows)]
    cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    let Ok(mut child) = cmd.spawn() else { return CliOutcome::Failed };
    let Some(stdout) = child.stdout.take() else { return CliOutcome::Failed };
    let run = async {
        let out = read_capped(stdout, STATUS_CAP).await;
        let Ok(Some(out)) = out else {
            let _ = child.start_kill();
            return CliOutcome::Failed;
        };
        match child.wait().await {
            Ok(s) if s.success() => CliOutcome::Ok(String::from_utf8_lossy(&out).into_owned()),
            _ => CliOutcome::Failed,
        }
    };
    match tokio::time::timeout(limit, run).await {
        Ok(r) => r,
        Err(_) => CliOutcome::TimedOut, // `child` is dropped here: killed
    }
}

/// Reads to the end, but never more than `cap + 1` bytes: `None` when there was more than `cap`.
pub async fn read_capped<R: tokio::io::AsyncRead + Unpin>(r: R, cap: usize) -> std::io::Result<Option<Vec<u8>>> {
    use tokio::io::AsyncReadExt;
    let mut buf = Vec::new();
    r.take(cap as u64 + 1).read_to_end(&mut buf).await?;
    Ok((buf.len() <= cap).then_some(buf))
}

/// This computer's Tailscale state (running, its own addresses), for deciding whether
/// Tailscale carries a connection (automatic reconnects, Q1). `None` when it can't be told:
/// phones, no CLI at a fixed path, an error, more than 3 s, or output Glance doesn't expect.
/// Fixed arguments, no shell, nothing from the webview or the network.
pub async fn self_status() -> Option<crate::rfb::trust::SelfStatus> {
    if cfg!(any(target_os = "android", target_os = "ios")) {
        return None;
    }
    let exe = tailscale_exe_fixed()?;
    let run = |args: &'static [&'static str]| async move {
        let mut cmd = tokio::process::Command::new(exe);
        cmd.env("TAILSCALE_BE_CLI", "1").args(args).kill_on_drop(true);
        cmd.stdin(std::process::Stdio::null()).stderr(std::process::Stdio::null());
        #[cfg(windows)]
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
        let out = cmd.output().await.ok()?;
        out.status.success().then(|| String::from_utf8_lossy(&out.stdout).into_owned())
    };
    let ask = async {
        // `--peers=false` keeps it small; older CLIs don't have the flag.
        match run(&["status", "--json", "--peers=false"]).await {
            Some(out) => Some(out),
            None => run(&["status", "--json"]).await,
        }
    };
    let out = tokio::time::timeout(std::time::Duration::from_secs(3), ask).await.ok()??;
    crate::rfb::trust::parse_self_status(&out)
}

/// The real probe for `rfb::start`.
pub struct CliProbe;

impl crate::rfb::TailscaleProbe for CliProbe {
    fn self_status(&self) -> std::pin::Pin<Box<dyn std::future::Future<Output = Option<crate::rfb::trust::SelfStatus>> + Send + '_>> {
        Box::pin(self_status())
    }
}

/// A command for the Tailscale CLI. The macOS app bundle's binary is both the GUI and the CLI,
/// and picks by looking at its environment: launched from Finder or the Dock, Glance has almost
/// none, so the binary would try to start the GUI and print a plain-text error to stdout instead
/// of running the command. `TAILSCALE_BE_CLI` forces CLI mode; other platforms ignore it.
fn tailscale_cmd() -> tokio::process::Command {
    let mut cmd = tokio::process::Command::new(tailscale_exe());
    cmd.env("TAILSCALE_BE_CLI", "1");
    cmd
}

pub async fn peers() -> Result<Vec<Peer>, String> {
    if cfg!(any(target_os = "android", target_os = "ios")) {
        return Err("Tailnet discovery isn't available on phones. Add machines by address.".into());
    }
    let mut cmd = tailscale_cmd();
    cmd.args(["status", "--json"]);
    #[cfg(windows)]
    cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW: no console flash
    let out = cmd
        .output()
        .await
        .map_err(|e| format!("Tailscale isn't installed on this computer ({e})."))?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
        return Err(if err.is_empty() { "Tailscale isn't running.".into() } else { err });
    }
    let v: Value = serde_json::from_slice(&out.stdout).map_err(|e| format!("Unexpected Tailscale output: {e}"))?;
    if let Some(state) = v["BackendState"].as_str() {
        if state != "Running" {
            return Err(format!("Tailscale is {}. Connect it to see your machines.", state.to_lowercase()));
        }
    }
    let mut list: Vec<Peer> = v["Peer"]
        .as_object()
        .map(|m| m.values().filter_map(to_peer).collect())
        .unwrap_or_default();
    list.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    Ok(list)
}

fn to_peer(p: &Value) -> Option<Peer> {
    let ips: Vec<&str> = p["TailscaleIPs"].as_array()?.iter().filter_map(|v| v.as_str()).collect();
    let ip = ips.iter().find(|ip| !ip.contains(':')).or(ips.first())?.to_string();
    // Every tailnet member picks its own host name and OS string: cleaned and capped (F-6).
    let dns_name = clean_text(p["DNSName"].as_str().unwrap_or("").trim_end_matches('.'));
    let host = clean_text(p["HostName"].as_str().unwrap_or(""));
    let mut name = if host.is_empty() || host == "localhost" {
        dns_name.split('.').next().unwrap_or("").to_string()
    } else {
        host
    };
    if name.is_empty() {
        name = ip.clone();
    }
    Some(Peer {
        name,
        dns_name,
        ip,
        os: clean_text(p["OS"].as_str().unwrap_or("")),
        online: p["Online"].as_bool().unwrap_or(false),
        tags: parse_tags(&p["Tags"]),
    })
}

/// The longest host name, DNS name or OS string a machine shows (F-6).
const PEER_TEXT_MAX: usize = 255;

/// Peer-reported text as shown: control and bidi-format characters dropped (they could make one
/// machine's name look like another's), at most `PEER_TEXT_MAX` characters.
fn clean_text(s: &str) -> String {
    s.chars().filter(|&c| !c.is_control() && !is_bidi_format(c) && !is_invisible(c)).take(PEER_TEXT_MAX).collect()
}

fn is_bidi_format(c: char) -> bool {
    matches!(c, '\u{061C}' | '\u{200E}' | '\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}')
}

/// Zero-width and other invisible format characters, which could pad a lookalike name (C-2).
fn is_invisible(c: char) -> bool {
    matches!(c, '\u{200B}'..='\u{200D}' | '\u{2060}' | '\u{FEFF}' | '\u{00AD}')
}

/// At most this many tags per peer.
const MAX_TAGS: usize = 16;

/// A peer's `Tags`: only strings matching `^tag:[A-Za-z0-9-]{1,63}$`, de-duplicated, sorted, at
/// most `MAX_TAGS`. Absent, `null` or not an array gives none.
fn parse_tags(v: &Value) -> Vec<String> {
    let Some(list) = v.as_array() else { return Vec::new() };
    let mut tags: Vec<String> = list.iter().filter_map(Value::as_str).filter(|t| is_tag(t)).map(str::to_string).collect();
    tags.sort();
    tags.dedup();
    tags.truncate(MAX_TAGS);
    tags
}

fn is_tag(s: &str) -> bool {
    s.strip_prefix("tag:")
        .is_some_and(|name| (1..=63).contains(&name.len()) && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-'))
}

/// Runs a command without a console window and returns stdout, or stderr as the error.
pub async fn run(exe: &str, args: &[&str]) -> Result<String, String> {
    run_cmd(tokio::process::Command::new(exe), exe, args).await
}

async fn run_cmd(mut cmd: tokio::process::Command, exe: &str, args: &[&str]) -> Result<String, String> {
    cmd.args(args);
    #[cfg(windows)]
    cmd.creation_flags(0x0800_0000);
    let out = cmd.output().await.map_err(|e| format!("Couldn't run {exe}: {e}"))?;
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).into_owned())
    } else {
        let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
        Err(if err.is_empty() { format!("{exe} failed") } else { err })
    }
}

pub async fn tailscale(args: &[&str]) -> Result<String, String> {
    if cfg!(any(target_os = "android", target_os = "ios")) {
        return Err("This needs the Tailscale command-line tool, which phones don't have.".into());
    }
    run_cmd(tailscale_cmd(), "tailscale", args).await
}

/// Sends files to a machine with Taildrop (`tailscale file cp`). On the receiving end they
/// land in Downloads (macOS, Windows) or wait for `tailscale file get` (Linux).
pub async fn send_files(host: &str, paths: &[String]) -> Result<(), String> {
    if paths.is_empty() {
        return Ok(());
    }
    let target = format!("{host}:");
    let mut args: Vec<&str> = vec!["file", "cp"];
    args.extend(paths.iter().map(|p| p.as_str()));
    args.push(&target);
    tailscale(&args).await.map(|_| ())
}

/// This machine's Tailscale IPv4 address.
pub async fn self_ip() -> Result<std::net::Ipv4Addr, String> {
    let out = tailscale(&["ip", "-4"]).await?;
    out.lines()
        .find_map(|l| l.trim().parse().ok())
        .ok_or_else(|| "Tailscale has no IPv4 address. Is it connected?".to_string())
}

/// Private LAN addresses Tailscale sees for each online peer, keyed by its Tailscale IP.
/// Used by the wake relay to find a machine's MAC address in the ARP table.
pub async fn lan_addresses() -> Vec<(String, Vec<std::net::Ipv4Addr>)> {
    let Ok(out) = tailscale(&["status", "--json"]).await else { return vec![] };
    let Ok(v) = serde_json::from_str::<Value>(&out) else { return vec![] };
    let Some(peers) = v["Peer"].as_object() else { return vec![] };
    peers
        .values()
        .filter_map(|p| {
            let ts = p["TailscaleIPs"].as_array()?.iter().filter_map(|x| x.as_str()).find(|x| !x.contains(':'))?;
            let mut lan: Vec<std::net::Ipv4Addr> = p["Addrs"]
                .as_array()
                .into_iter()
                .flatten()
                .chain(std::iter::once(&p["CurAddr"]))
                .filter_map(|a| a.as_str()?.rsplit_once(':')?.0.parse().ok())
                .filter(|ip: &std::net::Ipv4Addr| ip.is_private())
                .collect();
            lan.sort();
            lan.dedup();
            Some((ts.to_string(), lan))
        })
        .collect()
}

/// Who is behind a tailnet address, from `tailscale whois`.
#[derive(Debug, Clone, PartialEq)]
pub struct Identity {
    /// The Tailscale user's ID (absent for tagged devices).
    pub user_id: Option<i64>,
    pub login: String,
    pub device: String,
    /// Tagged devices belong to the tailnet, not to a person.
    pub tagged: bool,
}

pub async fn whois(ip: std::net::IpAddr) -> Result<Identity, String> {
    let out = tailscale(&["whois", "--json", &ip.to_string()]).await?;
    let v: Value = serde_json::from_str(&out).map_err(|e| format!("Unexpected Tailscale output: {e}"))?;
    parse_whois(&v).ok_or_else(|| "Tailscale doesn't know that address".to_string())
}

fn parse_whois(v: &Value) -> Option<Identity> {
    let node = v.get("Node")?;
    let tagged = node["Tags"].as_array().is_some_and(|t| !t.is_empty());
    let device = node["ComputedName"]
        .as_str()
        .filter(|s| !s.is_empty())
        .or_else(|| node["Hostinfo"]["Hostname"].as_str())
        .map(str::to_string)
        .or_else(|| node["Name"].as_str().map(|n| n.split('.').next().unwrap_or(n).to_string()))
        .unwrap_or_default();
    Some(Identity {
        user_id: if tagged { None } else { node["User"].as_i64() },
        login: v["UserProfile"]["LoginName"].as_str().unwrap_or_default().to_string(),
        device,
        tagged,
    })
}

/// This computer's Tailscale user ID and login name.
pub async fn self_user() -> Result<(i64, String), String> {
    let out = tailscale(&["status", "--json"]).await?;
    let v: Value = serde_json::from_str(&out).map_err(|e| format!("Unexpected Tailscale output: {e}"))?;
    let id = v["Self"]["UserID"].as_i64().ok_or("Tailscale didn't report this computer's user")?;
    let login = v["User"][id.to_string()]["LoginName"].as_str().unwrap_or_default().to_string();
    Ok((id, login))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// SEC-7 (NFR-3): the check's CLI call has fixed arguments and only ever a fixed install path.
    #[test]
    fn status_args_fixed() {
        assert_eq!(STATUS_ARGS, ["status", "--json"]);
        if let Some(exe) = tailscale_exe_fixed() {
            assert!(fixed_candidates().contains(&exe), "{exe}");
        }
        for p in fixed_candidates() {
            assert!(std::path::Path::new(p).is_absolute(), "{p}");
        }
    }

    /// SEC-7 (F-6): more than the cap is refused, without reading (or keeping) more than cap + 1.
    #[tokio::test]
    async fn read_capped() {
        let nine = vec![b'x'; 9 << 20];
        assert_eq!(super::read_capped(&nine[..], STATUS_CAP).await.unwrap(), None);
        let eight = vec![b'y'; STATUS_CAP];
        assert_eq!(super::read_capped(&eight[..], STATUS_CAP).await.unwrap().map(|v| v.len()), Some(STATUS_CAP));
        assert_eq!(super::read_capped(&b"{}"[..], STATUS_CAP).await.unwrap(), Some(b"{}".to_vec()));
        // A reader that never ends: only cap + 1 bytes are ever taken from it.
        let endless = tokio::io::repeat(b'z');
        assert_eq!(super::read_capped(endless, 1024).await.unwrap(), None);
    }

    /// SEC-7: a real piped child whose output passes the cap is cut off and refused (a shell
    /// built in to the OS stands in for the CLI; nothing from Tailscale is run).
    #[tokio::test]
    async fn read_capped_piped_child() {
        let (exe, args): (&str, &[&str]) =
            if cfg!(windows) { ("cmd", &["/C", "for /L %i in (1,1,4000) do @echo 0123456789"]) } else { ("sh", &["-c", "yes 0123456789 | head -n 4000"]) };
        let mut child = tokio::process::Command::new(exe)
            .args(args)
            .stdout(std::process::Stdio::piped())
            .stdin(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .kill_on_drop(true)
            .spawn()
            .unwrap();
        let out = child.stdout.take().unwrap();
        assert_eq!(super::read_capped(out, 4096).await.unwrap(), None, "more than 4 KiB");
        let _ = child.start_kill();
        let mut child = tokio::process::Command::new(exe).args(args).stdout(std::process::Stdio::piped()).spawn().unwrap();
        let out = child.stdout.take().unwrap();
        let all = super::read_capped(out, 1 << 20).await.unwrap().unwrap();
        assert!(all.len() >= 4000 * 11, "{}", all.len());
        let _ = child.wait().await;
    }

    #[test]
    fn whois_person_and_tagged() {
        let v: Value = serde_json::from_str(
            r#"{"Node":{"ID":1,"Name":"alice-laptop.tail1234.ts.net.","User":42,"ComputedName":"alice-laptop","Hostinfo":{"Hostname":"Alices-MacBook"}},
                "UserProfile":{"ID":42,"LoginName":"alice@example.com","DisplayName":"Alice"}}"#,
        )
        .unwrap();
        assert_eq!(
            parse_whois(&v),
            Some(Identity { user_id: Some(42), login: "alice@example.com".into(), device: "alice-laptop".into(), tagged: false })
        );
        let v: Value = serde_json::from_str(
            r#"{"Node":{"Name":"server.tail1234.ts.net.","User":99,"Tags":["tag:server"]},"UserProfile":{"LoginName":"tagged-devices"}}"#,
        )
        .unwrap();
        let id = parse_whois(&v).unwrap();
        assert!(id.tagged);
        assert_eq!(id.user_id, None);
        assert_eq!(id.device, "server");
    }

    /// WI-005 FR-6: `Tags` absent, null, not an array, empty and present.
    #[test]
    fn peer_tags_absent_empty_present() {
        let peer = |tags: &str| {
            let v: Value = serde_json::from_str(&format!(
                r#"{{"TailscaleIPs":["100.64.0.1"],"HostName":"box","DNSName":"box.example.ts.net.","OS":"linux","Online":true{tags}}}"#
            ))
            .unwrap();
            to_peer(&v).unwrap().tags
        };
        assert!(peer("").is_empty());
        assert!(peer(r#","Tags":null"#).is_empty());
        assert!(peer(r#","Tags":[]"#).is_empty());
        assert!(peer(r#","Tags":"tag:server""#).is_empty());
        assert_eq!(peer(r#","Tags":["tag:server"]"#), vec!["tag:server".to_string()]);
    }

    /// WI-005 FR-6, SEC-6: only well-formed tags pass; duplicates go; sorted, at most 16.
    #[test]
    fn peer_tags_invalid_dropped_and_capped() {
        let long = format!("tag:{}", "a".repeat(64));
        let max = format!("tag:{}", "b".repeat(63));
        let v = serde_json::json!([
            5, null, {"a": 1}, "server", "tag:", "tag:with space", "tag:<img>", "tag:ünï", "tag:a_b", long, max,
            "tag:web", "tag:web", "tag:db-1"
        ]);
        assert_eq!(parse_tags(&v), vec![max, "tag:db-1".to_string(), "tag:web".to_string()]);
        let many: Vec<String> = (0..40).map(|i| format!("tag:t{i:02}")).collect();
        let got = parse_tags(&serde_json::json!(many));
        assert_eq!(got.len(), 16);
        assert_eq!(got.first().map(String::as_str), Some("tag:t00"));
        assert!(got.windows(2).all(|w| w[0] < w[1]));
    }

    /// WI-005 SEC-6 (F-6): host name, DNS name and OS lose control and bidi characters and are
    /// capped at 255 characters; a name that cleans to nothing falls back to the IP.
    #[test]
    fn peer_text_cleaned_and_capped() {
        let v = serde_json::json!({
            "TailscaleIPs": ["100.64.0.9"],
            "HostName": "safe\u{202E}gpj.exe\u{0007}\n",
            "DNSName": format!("{}.example.ts.net.", "d".repeat(400)),
            "OS": format!("lin\u{2066}ux{}", "x".repeat(300)),
            "Online": true
        });
        let p = to_peer(&v).unwrap();
        assert_eq!(p.name, "safegpj.exe");
        assert_eq!(p.dns_name.chars().count(), 255);
        assert_eq!(p.os.chars().count(), 255);
        assert!(p.os.starts_with("linux"));
        let v = serde_json::json!({"TailscaleIPs": ["100.64.0.10"], "HostName": "\u{200F}\u{2069}", "DNSName": "", "Online": false});
        assert_eq!(to_peer(&v).unwrap().name, "100.64.0.10");
        let v = serde_json::json!({"TailscaleIPs": ["100.64.0.11"], "HostName": "localhost", "DNSName": "pi.example.ts.net."});
        assert_eq!(to_peer(&v).unwrap().name, "pi");
        let v = serde_json::json!({"TailscaleIPs": ["100.64.0.12"], "HostName": "st\u{200B}udio\u{200D}-mac\u{2060}\u{FEFF}\u{00AD}"});
        assert_eq!(to_peer(&v).unwrap().name, "studio-mac");
    }
}
