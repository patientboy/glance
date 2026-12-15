mod rfb;
mod tailscale;

use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde::Serialize;
use tauri::ipc::{Channel, InvokeResponseBody};
use tauri::State;

#[derive(Default)]
struct AppState {
    session: Mutex<Option<rfb::Session>>,
    /// Last clipboard text exchanged, so we don't echo the Mac's clipboard back to it.
    clip_last: Arc<Mutex<String>>,
}

impl AppState {
    fn send(&self, m: rfb::Out) {
        if let Some(s) = self.session.lock().unwrap().as_ref() {
            s.send(m);
        }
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
    opts: rfb::ConnectOptions,
    on_event: Channel<InvokeResponseBody>,
) -> Result<(), String> {
    drop(state.session.lock().unwrap().take());

    let sink: rfb::Sink = Arc::new(move |bytes| {
        let _ = on_event.send(InvokeResponseBody::Raw(bytes));
    });
    let last = state.clip_last.clone();
    let clip: rfb::ClipSink = Arc::new(move |text: String| {
        clipboard::set(&text);
        *last.lock().unwrap() = clipboard::get().unwrap_or(text);
    });

    let session = rfb::start(opts, sink, clip).await.map_err(|e| format!("{e:#}"))?;
    *state.session.lock().unwrap() = Some(session);
    Ok(())
}

#[tauri::command]
fn disconnect(state: State<'_, AppState>) {
    drop(state.session.lock().unwrap().take());
}

#[tauri::command]
fn pointer(state: State<'_, AppState>, mask: u8, x: u16, y: u16) {
    state.send(rfb::Out::Pointer { mask, x, y });
}

#[tauri::command]
fn key(state: State<'_, AppState>, down: bool, keysym: u32) {
    state.send(rfb::Out::Key { down, keysym });
}

/// Send the local clipboard to the Mac if it changed since we last saw it.
#[tauri::command]
fn push_clipboard(state: State<'_, AppState>) {
    let Some(text) = clipboard::get() else { return };
    let mut last = state.clip_last.lock().unwrap();
    if text.is_empty() || *last == text {
        return;
    }
    *last = text.clone();
    drop(last);
    state.send(rfb::Out::CutText(text.replace("\r\n", "\n")));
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
        .invoke_handler(tauri::generate_handler![
            platform,
            connect,
            disconnect,
            pointer,
            key,
            push_clipboard,
            list_peers,
            probe,
            get_saved_password,
            save_password,
            forget_password
        ])
        .run(tauri::generate_context!())
        .expect("error while running Glance");
}
