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

pub async fn peers() -> Result<Vec<Peer>, String> {
    if cfg!(any(target_os = "android", target_os = "ios")) {
        return Err("Tailnet discovery isn't available on phones. Add machines by address.".into());
    }
    let mut cmd = tokio::process::Command::new(tailscale_exe());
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
