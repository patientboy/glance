//! macOS Screen Sharing on this Mac: check it, turn it on, or open its page in System Settings.
//! Who may log in and the VNC password can only be set in System Settings, so Glance links there.
//! The commands exist on every platform (the UI only shows them on macOS).

use std::time::Duration;

/// Is anything serving VNC on this Mac? Screen Sharing and Remote Management both listen on
/// 5900 (through launchd), so a local connection tells us without admin rights.
#[tauri::command]
pub async fn mac_sharing_status() -> bool {
    if !cfg!(target_os = "macos") {
        return false;
    }
    matches!(
        tokio::time::timeout(Duration::from_millis(800), tokio::net::TcpStream::connect(("127.0.0.1", 5900))).await,
        Ok(Ok(_))
    )
}

/// Turns Screen Sharing on. macOS asks for an administrator password with its own prompt.
#[tauri::command]
pub async fn mac_sharing_enable() -> Result<(), String> {
    if !cfg!(target_os = "macos") {
        return Err("Only available on macOS".into());
    }
    // `bootstrap` fails if the service is already loaded, which is fine.
    const SCRIPT: &str = "do shell script \"launchctl enable system/com.apple.screensharing; \
        launchctl bootstrap system /System/Library/LaunchDaemons/com.apple.screensharing.plist 2>/dev/null; true\" \
        with administrator privileges with prompt \"Glance wants to turn on Screen Sharing so your other devices can connect to this Mac.\"";
    match crate::tailscale::run("/usr/bin/osascript", &["-e", SCRIPT]).await {
        Ok(_) => {}
        Err(e) if e.contains("-128") || e.to_lowercase().contains("cancel") => return Err("Cancelled".into()),
        Err(e) => return Err(e),
    }
    // launchd needs a moment to open the port.
    for _ in 0..10 {
        if mac_sharing_status().await {
            return Ok(());
        }
        tokio::time::sleep(Duration::from_millis(300)).await;
    }
    Err("macOS didn't turn it on".into())
}

/// Opens System Settings at Sharing → Screen Sharing.
#[tauri::command]
pub async fn mac_sharing_open() -> Result<(), String> {
    if !cfg!(target_os = "macos") {
        return Err("Only available on macOS".into());
    }
    crate::tailscale::run(
        "/usr/bin/open",
        &["x-apple.systempreferences:com.apple.preferences.sharing?Services_ScreenSharing"],
    )
    .await
    .map(|_| ())
}
