mod rfb;
mod tailscale;

use std::sync::{Arc, Mutex};
use std::time::Duration;

use tauri::ipc::{Channel, InvokeResponseBody};
use tauri::State;

const KEYRING_SERVICE: &str = "Glance VNC";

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
        let text = text.replace("\r\n", "\n").replace('\n', "\r\n");
        if let Ok(mut cb) = arboard::Clipboard::new() {
            let _ = cb.set_text(text.clone());
        }
        *last.lock().unwrap() = text;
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

/// Send the Windows clipboard to the Mac if it changed since we last saw it.
#[tauri::command]
fn push_clipboard(state: State<'_, AppState>) {
    let Ok(text) = arboard::Clipboard::new().and_then(|mut c| c.get_text()) else { return };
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

fn keyring_entry(host: &str, username: &str) -> Result<keyring::Entry, String> {
    keyring::Entry::new(KEYRING_SERVICE, &format!("{username}@{host}")).map_err(|e| e.to_string())
}

#[tauri::command]
fn get_saved_password(host: String, username: String) -> Option<String> {
    keyring_entry(&host, &username).ok()?.get_password().ok()
}

#[tauri::command]
fn save_password(host: String, username: String, password: String) -> Result<(), String> {
    keyring_entry(&host, &username)?.set_password(&password).map_err(|e| e.to_string())
}

#[tauri::command]
fn forget_password(host: String, username: String) {
    if let Ok(e) = keyring_entry(&host, &username) {
        let _ = e.delete_credential();
    }
}

pub fn run() {
    tauri::Builder::default()
        .manage(AppState::default())
        .invoke_handler(tauri::generate_handler![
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
