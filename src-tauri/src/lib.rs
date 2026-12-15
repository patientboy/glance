mod rfb;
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
    /// One session per window (keyed by window label), so several machines can be open at once.
    sessions: Mutex<HashMap<String, rfb::Session>>,
    /// Last clipboard text exchanged, so we don't echo the remote clipboard back to it.
    clip_last: Arc<Mutex<String>>,
    /// The Wake-on-LAN relay's tasks, while it's on.
    relay: Mutex<Vec<tokio::task::AbortHandle>>,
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

/// Saved passwords: Windows Credential Manager / Apple Keychain.
#[cfg(any(windows, target_os = "macos", target_os = "ios"))]
mod secrets {
    const SERVICE: &str = "Glance VNC";
    pub const AVAILABLE: bool = true;

    fn entry(host: &str, user: &str) -> Result<keyring::Entry, String> {
        keyring::Entry::new(SERVICE, &format!("{user}@{host}")).map_err(|e| e.to_string())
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
    opts: rfb::ConnectOptions,
    on_event: Channel<InvokeResponseBody>,
) -> Result<(), String> {
    let label = webview.window().label().to_string();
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
fn disconnect(state: State<'_, AppState>, webview: Webview) {
    state.end(webview.window().label());
}

#[tauri::command]
fn pointer(state: State<'_, AppState>, webview: Webview, mask: u8, x: u16, y: u16) {
    state.send(webview.window().label(), rfb::Out::Pointer { mask, x, y });
}

#[tauri::command]
fn key(state: State<'_, AppState>, webview: Webview, down: bool, keysym: u32) {
    state.send(webview.window().label(), rfb::Out::Key { down, keysym });
}

/// Send the local clipboard to the Mac if it changed since we last saw it.
#[tauri::command]
fn push_clipboard(state: State<'_, AppState>, webview: Webview) {
    let Some(text) = clipboard::get() else { return };
    let mut last = state.clip_last.lock().unwrap();
    if text.is_empty() || *last == text {
        return;
    }
    *last = text.clone();
    drop(last);
    state.send(webview.window().label(), rfb::Out::CutText(text.replace("\r\n", "\n")));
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

/// Turns this computer into a wake relay for its network (or stops it). Returns the address.
#[tauri::command]
async fn relay_set(state: State<'_, AppState>, enabled: bool) -> Result<Option<String>, String> {
    for t in state.relay.lock().unwrap().drain(..) {
        t.abort();
    }
    if !enabled {
        return Ok(None);
    }
    let (tasks, ip) = wake::start_relay().await?;
    *state.relay.lock().unwrap() = tasks;
    Ok(Some(ip.to_string()))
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

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let builder = tauri::Builder::default().plugin(tauri_plugin_opener::init());
    // In-app updates: desktop only (phones update through their store or a sideload).
    #[cfg(desktop)]
    let builder = builder
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(tauri_plugin_process::init());
    builder
        .manage(AppState::default())
        .setup(|app| {
            if let Ok(dir) = app.path().app_data_dir() {
                wake::set_store(dir.join("wake-macs.json"));
            }
            Ok(())
        })
        .on_window_event(|window, event| {
            // Closing a window ends its session.
            if let tauri::WindowEvent::Destroyed = event {
                window.state::<AppState>().end(window.label());
            }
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
            relay_set,
            list_peers,
            probe,
            get_saved_password,
            save_password,
            forget_password
        ])
        .run(tauri::generate_context!())
        .expect("error while running Glance");
}
