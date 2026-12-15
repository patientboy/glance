//! Running in the background (desktop only): settings kept on the Rust side, the wake relay
//! started without a window, start at sign-in, the tray icon, and hiding to the tray on close.
//!
//! Glance "keeps running" when the wake relay is on or it starts at sign-in. Then it has a tray
//! icon, and closing the main window hides it instead of quitting. `--background` (what the
//! sign-in entry passes) starts with the main window hidden.

use std::path::PathBuf;
use std::sync::Mutex;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use tauri::menu::{CheckMenuItem, Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, Manager, Runtime, State};
use tauri_plugin_autostart::ManagerExt;

use crate::wake;

pub const BACKGROUND_ARG: &str = "--background";
const TRAY: &str = "glance";

/// Settings the app needs before (or without) a window: the webview's localStorage can't be
/// read then. UI-only preferences (theme, scale) stay in localStorage.
#[derive(Serialize, Deserialize, Default, Clone)]
#[serde(default, rename_all = "camelCase")]
pub struct Settings {
    pub relay: bool,
    pub share: crate::share::ShareSettings,
}

#[derive(Serialize, Clone, Default)]
#[serde(rename_all = "camelCase")]
pub struct RelayStatus {
    pub enabled: bool,
    /// The address other devices use, once it's listening.
    pub address: Option<String>,
    /// Why it isn't listening yet (it keeps retrying while enabled).
    pub error: Option<String>,
}

#[derive(Default)]
pub struct Background {
    path: Mutex<Option<PathBuf>>,
    settings: Mutex<Settings>,
    relay_status: Mutex<RelayStatus>,
    /// The task that starts the relay (retrying until Tailscale is up) and the relay's own tasks.
    relay_starter: Mutex<Option<tauri::async_runtime::JoinHandle<()>>>,
    relay_tasks: Mutex<Vec<tokio::task::AbortHandle>>,
}

impl Background {
    fn save(&self) {
        let Some(path) = self.path.lock().unwrap().clone() else { return };
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        if let Ok(json) = serde_json::to_vec_pretty(&*self.settings.lock().unwrap()) {
            let _ = std::fs::write(path, json);
        }
    }
}

/// The saved settings.
pub fn settings<R: Runtime>(app: &AppHandle<R>) -> Settings {
    app.state::<Background>().settings.lock().unwrap().clone()
}

/// Changes and saves the settings.
pub fn update_settings<R: Runtime>(app: &AppHandle<R>, f: impl FnOnce(&mut Settings)) {
    let bg = app.state::<Background>();
    f(&mut bg.settings.lock().unwrap());
    bg.save();
    sync_tray(app);
}

/// Is Glance set to keep running when its window closes?
pub fn keeps_running<R: Runtime>(app: &AppHandle<R>) -> bool {
    let s = settings(app);
    s.relay || s.share.enabled || autostart_enabled(app)
}

/// Turns on start at sign-in (when sharing is first turned on).
pub fn enable_autostart<R: Runtime>(app: &AppHandle<R>) {
    let _ = app.autolaunch().enable();
}

fn autostart_enabled<R: Runtime>(app: &AppHandle<R>) -> bool {
    app.autolaunch().is_enabled().unwrap_or(false)
}

/// Called once from `setup`: load settings, start the relay if it's on, show the tray, and show
/// the main window unless Glance was started in the background.
pub fn setup<R: Runtime>(app: &AppHandle<R>) {
    let bg = app.state::<Background>();
    if let Ok(dir) = app.path().app_data_dir() {
        let path = dir.join("settings.json");
        if let Ok(bytes) = std::fs::read(&path) {
            if let Ok(s) = serde_json::from_slice::<Settings>(&bytes) {
                *bg.settings.lock().unwrap() = s;
            }
        }
        *bg.path.lock().unwrap() = Some(path);
    }
    if bg.settings.lock().unwrap().relay {
        start_relay(app);
    }
    crate::share::apply(app, false);
    sync_tray(app);

    let hidden = std::env::args().any(|a| a == BACKGROUND_ARG);
    // Started in the background with nothing to do (e.g. sign-in start was turned off since):
    // show the window rather than run invisibly.
    if !hidden || !keeps_running(app) {
        show_main(app);
    }
}

pub fn show_main<R: Runtime>(app: &AppHandle<R>) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.show();
        let _ = w.unminimize();
        let _ = w.set_focus();
    }
}

// ───────────── Wake relay ─────────────

fn set_relay_status<R: Runtime>(app: &AppHandle<R>, status: RelayStatus) {
    *app.state::<Background>().relay_status.lock().unwrap() = status.clone();
    let _ = app.emit("relay-status", status);
}

fn stop_relay<R: Runtime>(app: &AppHandle<R>) {
    let bg = app.state::<Background>();
    if let Some(h) = bg.relay_starter.lock().unwrap().take() {
        h.abort();
    }
    for t in bg.relay_tasks.lock().unwrap().drain(..) {
        t.abort();
    }
    set_relay_status(app, RelayStatus::default());
}

/// Starts the relay, retrying every 10 seconds until Tailscale has an address (at sign-in,
/// Tailscale often connects a few seconds after Glance starts).
fn start_relay<R: Runtime>(app: &AppHandle<R>) {
    stop_relay(app);
    set_relay_status(app, RelayStatus { enabled: true, address: None, error: None });
    let handle = app.clone();
    let starter = tauri::async_runtime::spawn(async move {
        loop {
            match wake::start_relay().await {
                Ok((tasks, ip)) => {
                    *handle.state::<Background>().relay_tasks.lock().unwrap() = tasks;
                    set_relay_status(&handle, RelayStatus { enabled: true, address: Some(ip.to_string()), error: None });
                    return;
                }
                Err(e) => {
                    set_relay_status(&handle, RelayStatus { enabled: true, address: None, error: Some(e) });
                    tokio::time::sleep(Duration::from_secs(10)).await;
                }
            }
        }
    });
    *app.state::<Background>().relay_starter.lock().unwrap() = Some(starter);
}

fn set_relay<R: Runtime>(app: &AppHandle<R>, enabled: bool) {
    let bg = app.state::<Background>();
    bg.settings.lock().unwrap().relay = enabled;
    bg.save();
    if enabled {
        start_relay(app);
    } else {
        stop_relay(app);
    }
    sync_tray(app);
}

// ───────────── Tray ─────────────

/// Shows the tray icon while Glance keeps running, and keeps its menu in step with settings.
pub fn sync_tray<R: Runtime>(app: &AppHandle<R>) {
    if !keeps_running(app) {
        let _ = app.remove_tray_by_id(TRAY);
        return;
    }
    let Ok(menu) = tray_menu(app) else { return };
    let viewers = crate::share::viewer_count(app);
    let tip = match viewers {
        0 => "Glance".to_string(),
        1 => "Glance · someone is viewing this screen".to_string(),
        n => format!("Glance · {n} people are viewing this screen"),
    };
    if let Some(tray) = app.tray_by_id(TRAY) {
        let _ = tray.set_menu(Some(menu));
        let _ = tray.set_tooltip(Some(tip));
        return;
    }
    let mut b = TrayIconBuilder::with_id(TRAY)
        .tooltip(tip)
        .menu(&menu)
        // macOS menu-bar icons open their menu on click; on Windows a click opens the window.
        .show_menu_on_left_click(cfg!(target_os = "macos"))
        .on_menu_event(|app, ev| match ev.id().as_ref() {
            "open" => show_main(app),
            "relay" => {
                let on = !app.state::<Background>().settings.lock().unwrap().relay;
                set_relay(app, on);
            }
            "share" => {
                update_settings(app, |s| s.share.enabled = !s.share.enabled);
                crate::share::apply(app, true);
                let _ = app.emit("share-settings", settings(app).share);
            }
            "quit" => app.exit(0),
            _ => {}
        })
        .on_tray_icon_event(|tray, ev| {
            if cfg!(target_os = "macos") {
                return;
            }
            if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = ev {
                show_main(tray.app_handle());
            }
        });
    if let Some(icon) = app.default_window_icon() {
        b = b.icon(icon.clone());
    }
    let _ = b.build(app);
}

fn tray_menu<R: Runtime>(app: &AppHandle<R>) -> tauri::Result<Menu<R>> {
    let s = settings(app);
    let open = MenuItem::with_id(app, "open", "Open Glance", true, None::<&str>)?;
    let relay = CheckMenuItem::with_id(app, "relay", "Wake relay", true, s.relay, None::<&str>)?;
    let sep = PredefinedMenuItem::separator(app)?;
    let quit = MenuItem::with_id(app, "quit", "Quit Glance", true, None::<&str>)?;
    if crate::share::available() {
        let share = CheckMenuItem::with_id(app, "share", "Share this computer", true, s.share.enabled, None::<&str>)?;
        return Menu::with_items(app, &[&open, &share, &relay, &sep, &quit]);
    }
    Menu::with_items(app, &[&open, &relay, &sep, &quit])
}

// ───────────── Commands ─────────────

#[tauri::command]
pub fn relay_status(bg: State<'_, Background>) -> RelayStatus {
    bg.relay_status.lock().unwrap().clone()
}

/// Turns this computer into a wake relay for its network (or stops it), and remembers it.
/// Progress arrives as `relay-status` events.
#[tauri::command]
pub fn relay_set(app: AppHandle, enabled: bool) -> RelayStatus {
    set_relay(&app, enabled);
    app.state::<Background>().relay_status.lock().unwrap().clone()
}

#[tauri::command]
pub fn autostart_get(app: AppHandle) -> bool {
    autostart_enabled(&app)
}

#[tauri::command]
pub fn autostart_set(app: AppHandle, enabled: bool) -> Result<bool, String> {
    let al = app.autolaunch();
    let r = if enabled { al.enable() } else { al.disable() };
    r.map_err(|e| e.to_string())?;
    sync_tray(&app);
    Ok(autostart_enabled(&app))
}
