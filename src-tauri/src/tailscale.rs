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
    let candidates: &[&'static str] = if cfg!(windows) {
        &[r"C:\Program Files\Tailscale\tailscale.exe"]
    } else if cfg!(target_os = "macos") {
        &[
            "/Applications/Tailscale.app/Contents/MacOS/Tailscale",
            "/opt/homebrew/bin/tailscale",
            "/usr/local/bin/tailscale",
        ]
    } else {
        &["/usr/bin/tailscale", "/usr/local/bin/tailscale"]
    };
    candidates.iter().copied().find(|p| std::path::Path::new(p).exists())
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
    let dns_name = p["DNSName"].as_str().unwrap_or("").trim_end_matches('.').to_string();
    let host = p["HostName"].as_str().unwrap_or("");
    let name = if host.is_empty() || host == "localhost" {
        dns_name.split('.').next().unwrap_or(&ip).to_string()
    } else {
        host.to_string()
    };
    Some(Peer {
        name,
        dns_name,
        ip,
        os: p["OS"].as_str().unwrap_or("").to_string(),
        online: p["Online"].as_bool().unwrap_or(false),
    })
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
}
