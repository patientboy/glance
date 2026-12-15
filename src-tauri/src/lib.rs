#[cfg(desktop)]
mod background;
mod host;
mod mac_sharing;
mod rfb;
#[cfg(desktop)]
mod share;
mod tailscale;
mod wake;

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde::Serialize;
use tauri::ipc::{Channel, InvokeResponseBody};
use tauri::{Manager, State, Webview};

#[derive(Default)]
struct AppState {
    /// Open sessions, keyed by "window label:tab id": each window can hold several machines as tabs.
    sessions: Mutex<HashMap<String, rfb::Session>>,
    /// Last clipboard text exchanged, so we don't echo the remote clipboard back to it.
    clip_last: Arc<Mutex<String>>,
}

impl AppState {
    fn send(&self, label: &str, m: rfb::Out) {
        if let Some(s) = self.sessions.lock().unwrap().get(label) {
            s.send(m);
        }
    }
    fn end(&self, label: &str) {
        drop(self.sessions.lock().unwrap().remove(label));
    }
    /// Ends every session in a window (when it closes).
    fn end_window(&self, window: &str) {
        let prefix = format!("{window}:");
        let ended: Vec<_> = {
            let mut s = self.sessions.lock().unwrap();
            let keys: Vec<_> = s.keys().filter(|k| k.starts_with(&prefix)).cloned().collect();
            keys.into_iter().filter_map(|k| s.remove(&k)).collect()
        };
        drop(ended);
    }
}

/// The session key for a tab in a window.
fn key_for(webview: &Webview, sid: u32) -> String {
    format!("{}:{sid}", webview.window().label())
}

// ───────────── Platform shims ─────────────

/// System clipboard (desktop only for now).
#[cfg(not(any(target_os = "android", target_os = "ios")))]
mod clipboard {
    pub const AVAILABLE: bool = true;

    pub fn set(text: &str) {
        #[cfg(windows)]
        let text = text.replace("\r\n", "\n").replace('\n', "\r\n");
        if let Ok(mut cb) = arboard::Clipboard::new() {
            let _ = cb.set_text(text.to_string());
        }
    }

    pub fn get() -> Option<String> {
        arboard::Clipboard::new().and_then(|mut c| c.get_text()).ok()
    }
}

#[cfg(any(target_os = "android", target_os = "ios"))]
mod clipboard {
    pub const AVAILABLE: bool = false;
    pub fn set(_text: &str) {}
    pub fn get() -> Option<String> {
        None
    }
}

/// The name a saved password is kept under: `user@host`, or `@host` for a VNC password with
/// no username (no username is empty, so the two can't collide). Existing entries keep working.
#[cfg_attr(not(any(windows, target_os = "macos", target_os = "ios")), allow(dead_code))]
fn credential_name(host: &str, user: &str) -> String {
    format!("{}@{}", user.trim(), host.trim())
}

#[cfg(test)]
mod credential_tests {
    #[test]
    fn names() {
        assert_eq!(super::credential_name("100.64.0.1", "pi"), "pi@100.64.0.1");
        assert_eq!(super::credential_name("100.64.0.1", ""), "@100.64.0.1");
        assert_ne!(super::credential_name("h", ""), super::credential_name("h", " x"));
    }
}

/// Saved passwords: Windows Credential Manager / Apple Keychain.
#[cfg(any(windows, target_os = "macos", target_os = "ios"))]
mod secrets {
    const SERVICE: &str = "Glance VNC";
    pub const AVAILABLE: bool = true;

    fn entry(host: &str, user: &str) -> Result<keyring::Entry, String> {
        keyring::Entry::new(SERVICE, &super::credential_name(host, user)).map_err(|e| e.to_string())
    }
    pub fn get(host: &str, user: &str) -> Option<String> {
        entry(host, user).ok()?.get_password().ok()
    }
    pub fn set(host: &str, user: &str, password: &str) -> Result<(), String> {
        entry(host, user)?.set_password(password).map_err(|e| e.to_string())
    }
    pub fn forget(host: &str, user: &str) {
        if let Ok(e) = entry(host, user) {
            let _ = e.delete_credential();
        }
    }
}

#[cfg(not(any(windows, target_os = "macos", target_os = "ios")))]
mod secrets {
    pub const AVAILABLE: bool = false;
    pub fn get(_: &str, _: &str) -> Option<String> {
        None
    }
    pub fn set(_: &str, _: &str, _: &str) -> Result<(), String> {
        Err("Saving passwords isn't supported on this platform yet".into())
    }
    pub fn forget(_: &str, _: &str) {}
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Platform {
    os: &'static str,
    mobile: bool,
    /// Can list the tailnet via the local `tailscale` CLI.
    discovery: bool,
    clipboard: bool,
    save_passwords: bool,
    /// Where saved passwords go, for the UI label.
    secret_store: &'static str,
}

#[tauri::command]
fn platform() -> Platform {
    let os = std::env::consts::OS;
    let mobile = cfg!(any(target_os = "android", target_os = "ios"));
    Platform {
        os,
        mobile,
        discovery: !mobile,
        clipboard: clipboard::AVAILABLE,
        save_passwords: secrets::AVAILABLE,
        secret_store: if cfg!(windows) { "Windows Credential Manager" } else { "Keychain" },
    }
}

// ───────────── Commands ─────────────

#[tauri::command]
async fn connect(
    state: State<'_, AppState>,
    webview: Webview,
    sid: u32,
    opts: rfb::ConnectOptions,
    on_event: Channel<InvokeResponseBody>,
) -> Result<(), String> {
    let label = key_for(&webview, sid);
    state.end(&label);

    let sink: rfb::Sink = Arc::new(move |bytes| {
        let _ = on_event.send(InvokeResponseBody::Raw(bytes));
    });
    let last = state.clip_last.clone();
    let clip: rfb::ClipSink = Arc::new(move |text: String| {
        clipboard::set(&text);
        *last.lock().unwrap() = clipboard::get().unwrap_or(text);
    });

    let session = rfb::start(opts, sink, clip).await.map_err(|e| format!("{e:#}"))?;
    state.sessions.lock().unwrap().insert(label, session);
    Ok(())
}

#[tauri::command]
fn disconnect(state: State<'_, AppState>, webview: Webview, sid: u32) {
    state.end(&key_for(&webview, sid));
}

#[tauri::command]
fn pointer(state: State<'_, AppState>, webview: Webview, sid: u32, mask: u8, x: u16, y: u16) {
    state.send(&key_for(&webview, sid), rfb::Out::Pointer { mask, x, y });
}

#[tauri::command]
fn key(state: State<'_, AppState>, webview: Webview, sid: u32, down: bool, keysym: u32) {
    state.send(&key_for(&webview, sid), rfb::Out::Key { down, keysym });
}

/// Send the local clipboard to the Mac if it changed since we last saw it.
#[tauri::command]
fn push_clipboard(state: State<'_, AppState>, webview: Webview, sid: u32) {
    let Some(text) = clipboard::get() else { return };
    let mut last = state.clip_last.lock().unwrap();
    if text.is_empty() || *last == text {
        return;
    }
    *last = text.clone();
    drop(last);
    state.send(&key_for(&webview, sid), rfb::Out::CutText(text.replace("\r\n", "\n")));
}

/// Drag-and-drop file transfer, via Taildrop.
#[tauri::command]
async fn send_files(host: String, paths: Vec<String>) -> Result<(), String> {
    tailscale::send_files(&host, &paths).await
}

/// Wake a sleeping machine, directly or through a relay on its network.
#[tauri::command]
async fn wake(relay: Option<String>, ip: Option<String>, mac: Option<String>) -> wake::WakeReply {
    let mac = mac.filter(|m| !m.trim().is_empty());
    match relay.filter(|r| !r.trim().is_empty()) {
        Some(r) => wake::wake_via(&r, ip.as_deref(), mac.as_deref()).await,
        None => wake::wake_here(ip.as_deref(), mac.as_deref()).await,
    }
}

/// Phones can't share their screen (the UI hides it).
#[cfg(mobile)]
mod share {
    use serde_json::Value;
    #[tauri::command]
    pub fn share_status() -> Value {
        serde_json::json!({ "available": false, "enabled": false, "viewers": [] })
    }
    #[tauri::command]
    pub fn share_settings() -> Value {
        Value::Null
    }
    #[tauri::command]
    pub fn share_set(_settings: Value) -> Value {
        share_status()
    }
    #[tauri::command]
    pub fn share_set_password(_password: Option<String>) -> Result<(), String> {
        Err("Not available on phones".into())
    }
    #[tauri::command]
    pub fn share_answer(_id: u64, _allow: bool) {}
    #[tauri::command]
    pub fn share_disconnect(_id: u64) {}
    #[tauri::command]
    pub fn share_monitors() -> Vec<()> {
        Vec::new()
    }
}

/// Phones: no wake relay, no start at sign-in (the UI hides both).
#[cfg(mobile)]
mod background {
    #[derive(serde::Serialize, Default)]
    pub struct RelayStatus {
        enabled: bool,
    }
    #[tauri::command]
    pub fn relay_status() -> RelayStatus {
        RelayStatus::default()
    }
    #[tauri::command]
    pub fn relay_set(_enabled: bool) -> RelayStatus {
        RelayStatus::default()
    }
    #[tauri::command]
    pub fn autostart_get() -> bool {
        false
    }
    #[tauri::command]
    pub fn autostart_set(_enabled: bool) -> Result<bool, String> {
        Err("Not available on phones".into())
    }
}

#[tauri::command]
async fn list_peers() -> Result<Vec<tailscale::Peer>, String> {
    tailscale::peers().await
}

/// Is something listening on host:port? Used to badge machines with Screen Sharing on.
#[tauri::command]
async fn probe(host: String, port: u16) -> bool {
    matches!(
        tokio::time::timeout(Duration::from_millis(1500), tokio::net::TcpStream::connect((host.as_str(), port))).await,
        Ok(Ok(_))
    )
}

#[tauri::command]
fn get_saved_password(host: String, username: String) -> Option<String> {
    secrets::get(&host, &username)
}

#[tauri::command]
fn save_password(host: String, username: String, password: String) -> Result<(), String> {
    secrets::set(&host, &username, &password)
}

#[tauri::command]
fn forget_password(host: String, username: String) {
    secrets::forget(&host, &username)
}

/// Forgets the encrypted-login identity remembered for a server, so the next connection asks.
#[tauri::command]
fn forget_server_identity(host: String, port: u16) -> Result<(), String> {
    let host = host.trim();
    if host.is_empty() || host.len() > 255 || host.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return Err("That isn't a valid host name or address.".into());
    }
    rfb::trust::forget(&rfb::trust::endpoint(host, port))
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let builder = tauri::Builder::default();
    // Desktop only. Single instance goes first: opening Glance while it runs in the background
    // shows its window instead of starting a second copy.
    #[cfg(desktop)]
    let builder = builder
        .plugin(tauri_plugin_single_instance::init(|app, argv, _cwd| {
            if !argv.iter().any(|a| a == background::BACKGROUND_ARG) {
                background::show_main(app);
            }
        }))
        .plugin(tauri_plugin_autostart::init(
            tauri_plugin_autostart::MacosLauncher::LaunchAgent,
            Some(vec![background::BACKGROUND_ARG]),
        ))
        // In-app updates (phones update through their store or a sideload).
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(tauri_plugin_process::init())
        .manage(background::Background::default())
        .manage(share::Sharing::default());
    let app = builder
        .plugin(tauri_plugin_opener::init())
        .manage(AppState::default())
        .setup(|app| {
            if let Ok(dir) = app.path().app_data_dir() {
                wake::set_store(dir.join("wake-macs.json"));
                rfb::trust::set_store(dir.join("trusted-servers.json"));
                rfb::trust::set_ack_store(dir.join("unverified-logins.json"));
            }
            #[cfg(desktop)]
            background::setup(app.handle());
            Ok(())
        })
        .on_window_event(|window, event| match event {
            // While Glance keeps running (wake relay, start at sign-in), closing the main window
            // hides it to the tray.
            #[cfg(desktop)]
            tauri::WindowEvent::CloseRequested { api, .. }
                if window.label() == "main" && background::keeps_running(window.app_handle()) =>
            {
                api.prevent_close();
                let _ = window.hide();
                // The page disconnects from any machine it was showing.
                let _ = tauri::Emitter::emit(window, "hidden-to-tray", ());
            }
            // Closing a window ends its session.
            tauri::WindowEvent::Destroyed => window.state::<AppState>().end_window(window.label()),
            _ => {}
        })
        .invoke_handler(tauri::generate_handler![
            platform,
            connect,
            disconnect,
            pointer,
            key,
            push_clipboard,
            send_files,
            wake,
            background::relay_status,
            background::relay_set,
            background::autostart_get,
            background::autostart_set,
            share::share_status,
            share::share_settings,
            share::share_set,
            share::share_set_password,
            share::share_answer,
            share::share_disconnect,
            share::share_monitors,
            mac_sharing::mac_sharing_status,
            mac_sharing::mac_sharing_enable,
            mac_sharing::mac_sharing_open,
            list_peers,
            probe,
            get_saved_password,
            save_password,
            forget_password,
            forget_server_identity
        ])
        .build(tauri::generate_context!())
        .expect("error while running Glance");
    app.run(|_app, _event| {
        // macOS: clicking the Dock icon while the window is hidden brings it back.
        #[cfg(target_os = "macos")]
        if let tauri::RunEvent::Reopen { .. } = _event {
            background::show_main(_app);
        }
    });
}
