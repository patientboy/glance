//! "Share this computer" (desktop; screen capture is Windows-only for now): a VNC server that
//! listens only on this computer's Tailscale address, checks who is connecting with
//! `tailscale whois`, asks before letting in anyone who isn't the owner's own device, and
//! keeps a list of who is viewing. See docs/design/windows-sharing.md.

use std::collections::HashMap;
use std::io::Write;
use std::net::IpAddr;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, Weak};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, Manager, Runtime};
use tokio::net::TcpListener;
use tokio::sync::oneshot;

use crate::host::server::{serve, ServerConfig};
use crate::{background, tailscale, wake};

pub const DEFAULT_PORT: u16 = 5900;
const MAX_VIEWERS: usize = 2;
const ASK_TIMEOUT: Duration = Duration::from_secs(30);
const DENIED_FOR: Duration = Duration::from_secs(5 * 60);

/// Sharing settings, saved with the other background settings.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct ShareSettings {
    pub enabled: bool,
    /// Let other people on the tailnet ask to connect (otherwise only the owner's devices).
    pub others: bool,
    pub view_only: bool,
    pub monitor: usize,
    pub port: u16,
    /// A VNC password is saved (in the system's credential store).
    pub has_password: bool,
    /// Start at sign-in was already offered (turned on with the first share).
    pub autostart_offered: bool,
}

impl Default for ShareSettings {
    fn default() -> Self {
        Self { enabled: false, others: false, view_only: false, monitor: 0, port: DEFAULT_PORT, has_password: false, autostart_offered: false }
    }
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Viewer {
    pub id: u64,
    pub login: String,
    pub device: String,
    pub ip: String,
    /// Seconds since the Unix epoch.
    pub since: u64,
}

#[derive(Serialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase")]
pub struct ShareStatus {
    /// Sharing works on this platform.
    pub available: bool,
    pub enabled: bool,
    /// `100.x.y.z:5900` once listening.
    pub address: Option<String>,
    pub error: Option<String>,
    pub viewers: Vec<Viewer>,
}

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
struct Request {
    id: u64,
    login: String,
    device: String,
}

#[cfg(windows)]
type Source = crate::host::win::Share;
#[cfg(not(windows))]
struct Source;

#[derive(Default)]
pub struct Sharing {
    status: Mutex<ShareStatus>,
    listener: Mutex<Option<tauri::async_runtime::JoinHandle<()>>>,
    sessions: Mutex<HashMap<u64, tokio::task::AbortHandle>>,
    asks: Mutex<HashMap<u64, oneshot::Sender<bool>>>,
    denied: Mutex<HashMap<IpAddr, Instant>>,
    /// The running capture, shared by all viewers; it stops when the last one leaves.
    source: Mutex<Weak<Source>>,
    next_id: AtomicU64,
}

pub fn available() -> bool {
    cfg!(windows)
}

fn emit_status<R: Runtime>(app: &AppHandle<R>) {
    let s = app.state::<Sharing>().status.lock().unwrap().clone();
    let _ = app.emit("share-status", s);
    background::sync_tray(app);
}

fn set_status<R: Runtime>(app: &AppHandle<R>, f: impl FnOnce(&mut ShareStatus)) {
    f(&mut app.state::<Sharing>().status.lock().unwrap());
    emit_status(app);
}

pub fn viewer_count<R: Runtime>(app: &AppHandle<R>) -> usize {
    app.state::<Sharing>().status.lock().unwrap().viewers.len()
}

/// Starts or stops the listener to match the settings. `interactive`: the person just turned
/// sharing on, so it's fine to ask for administrator rights (for the firewall rule).
pub fn apply<R: Runtime>(app: &AppHandle<R>, interactive: bool) {
    let settings = background::settings(app).share;
    stop(app);
    if !settings.enabled || !available() {
        set_status(app, |s| {
            s.available = available();
            s.enabled = false;
            s.address = None;
            s.error = None;
        });
        return;
    }
    set_status(app, |s| {
        s.available = true;
        s.enabled = true;
        s.address = None;
        s.error = None;
    });
    let handle = app.clone();
    let task = tauri::async_runtime::spawn(async move {
        #[cfg(windows)]
        if let Err(e) = firewall::ensure(settings.port, interactive).await {
            log_line(&handle, &format!("firewall: {e}"));
        }
        #[cfg(not(windows))]
        let _ = interactive;
        // Retry until Tailscale is up (at sign-in it often connects a little after Glance).
        let listener = loop {
            match bind(settings.port).await {
                Ok(l) => break l,
                Err(e) => {
                    set_status(&handle, |s| s.error = Some(e));
                    tokio::time::sleep(Duration::from_secs(10)).await;
                }
            }
        };
        let addr = listener.local_addr().map(|a| a.to_string()).ok();
        set_status(&handle, |s| {
            s.address = addr;
            s.error = None;
        });
        loop {
            let Ok((stream, peer)) = listener.accept().await else { continue };
            let _ = stream.set_nodelay(true);
            let app = handle.clone();
            tokio::spawn(async move {
                if let Err(e) = connection(&app, stream, peer.ip()).await {
                    log_line(&app, &format!("refused {}: {e}", peer.ip()));
                }
            });
        }
    });
    *app.state::<Sharing>().listener.lock().unwrap() = Some(task);
}

/// Stops listening and disconnects everyone.
pub fn stop<R: Runtime>(app: &AppHandle<R>) {
    let sh = app.state::<Sharing>();
    if let Some(t) = sh.listener.lock().unwrap().take() {
        t.abort();
    }
    for (_, s) in sh.sessions.lock().unwrap().drain() {
        s.abort();
    }
    for (_, a) in sh.asks.lock().unwrap().drain() {
        let _ = a.send(false);
    }
    sh.status.lock().unwrap().viewers.clear();
}

/// Listens on this computer's Tailscale IPv4 address only.
async fn bind(port: u16) -> Result<TcpListener, String> {
    let ip = tailscale::self_ip().await?;
    TcpListener::bind((ip, port)).await.map_err(|e| {
        if e.kind() == std::io::ErrorKind::AddrInUse {
            format!("Port {port} is already in use, probably by another VNC server. Turn that off, or choose another port.")
        } else {
            format!("Couldn't listen on {ip}:{port}: {e}")
        }
    })
}

async fn connection<R: Runtime>(app: &AppHandle<R>, stream: tokio::net::TcpStream, ip: IpAddr) -> Result<(), String> {
    if !wake::from_tailnet(ip) {
        return Err("not a tailnet address".into());
    }
    let sh = app.state::<Sharing>();
    {
        let mut denied = sh.denied.lock().unwrap();
        denied.retain(|_, t| t.elapsed() < DENIED_FOR);
        if denied.contains_key(&ip) {
            return Err("denied recently".into());
        }
    }
    if sh.sessions.lock().unwrap().len() >= MAX_VIEWERS {
        return Err(format!("already {MAX_VIEWERS} viewers"));
    }
    let settings = background::settings(app).share;
    let who = tailscale::whois(ip).await?;
    let (me, _) = tailscale::self_user().await?;
    if who.tagged {
        return Err(format!("tagged device {}", who.device));
    }
    let own = who.user_id == Some(me);
    if !own {
        if !settings.others {
            return Err(format!("{} isn't one of your devices", who.login));
        }
        if !ask(app, &who).await {
            sh.denied.lock().unwrap().insert(ip, Instant::now());
            return Err(format!("{} wasn't allowed", who.login));
        }
    }

    let password = if settings.has_password { password_get() } else { None };
    let source = source(app, settings.monitor)?;
    let id = sh.next_id.fetch_add(1, Ordering::Relaxed) + 1;
    let viewer = Viewer { id, login: who.login.clone(), device: who.device.clone(), ip: ip.to_string(), since: now() };
    let cfg = ServerConfig { name: host_name(), password, view_only: settings.view_only };
    log_line(app, &format!("start {} ({}) from {ip}", who.login, who.device));

    let (screen, input) = source_parts(&source);
    let task = tokio::spawn(async move {
        let _keep = source; // capture runs while anyone is viewing
        serve(stream, screen, input, cfg).await
    });
    sh.sessions.lock().unwrap().insert(id, task.abort_handle());
    set_status(app, |s| s.viewers.push(viewer));

    let started = Instant::now();
    let result = task.await;
    let sh = app.state::<Sharing>();
    sh.sessions.lock().unwrap().remove(&id);
    set_status(app, |s| s.viewers.retain(|v| v.id != id));
    let how = match result {
        Ok(Ok(())) => "ended".to_string(),
        Ok(Err(e)) => format!("ended: {e:#}"),
        Err(_) => "disconnected from this computer".to_string(),
    };
    log_line(app, &format!("{how}: {} ({}) after {}s", who.login, who.device, started.elapsed().as_secs()));
    Ok(())
}

/// Asks the person at this computer whether to let someone in.
async fn ask<R: Runtime>(app: &AppHandle<R>, who: &tailscale::Identity) -> bool {
    let sh = app.state::<Sharing>();
    let id = sh.next_id.fetch_add(1, Ordering::Relaxed) + 1;
    let (tx, rx) = oneshot::channel();
    sh.asks.lock().unwrap().insert(id, tx);
    background::show_main(app);
    let _ = app.emit("share-request", Request { id, login: who.login.clone(), device: who.device.clone() });
    let answer = matches!(tokio::time::timeout(ASK_TIMEOUT, rx).await, Ok(Ok(true)));
    if app.state::<Sharing>().asks.lock().unwrap().remove(&id).is_some() {
        let _ = app.emit("share-request-closed", id);
    }
    answer
}

#[cfg(windows)]
fn source<R: Runtime>(app: &AppHandle<R>, monitor: usize) -> Result<Arc<Source>, String> {
    let sh = app.state::<Sharing>();
    let mut slot = sh.source.lock().unwrap();
    if let Some(s) = slot.upgrade() {
        return Ok(s);
    }
    let s = Arc::new(crate::host::win::Share::start(monitor));
    *slot = Arc::downgrade(&s);
    Ok(s)
}

#[cfg(not(windows))]
fn source<R: Runtime>(_app: &AppHandle<R>, _monitor: usize) -> Result<Arc<Source>, String> {
    Err("Sharing this computer is only available on Windows for now".into())
}

#[cfg(windows)]
fn source_parts(s: &Arc<Source>) -> (Arc<crate::host::fb::Screen>, Arc<dyn crate::host::server::Input>) {
    (s.screen.clone(), s.input.clone())
}

#[cfg(not(windows))]
fn source_parts(_: &Arc<Source>) -> (Arc<crate::host::fb::Screen>, Arc<dyn crate::host::server::Input>) {
    unreachable!("no source on this platform")
}

fn host_name() -> String {
    std::env::var("COMPUTERNAME").or_else(|_| std::env::var("HOSTNAME")).unwrap_or_else(|_| "Glance".into())
}

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

/// Appends a line to share-log.txt in the app data folder.
fn log_line<R: Runtime>(app: &AppHandle<R>, msg: &str) {
    let Ok(dir) = app.path().app_data_dir() else { return };
    let _ = std::fs::create_dir_all(&dir);
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(dir.join("share-log.txt")) {
        let _ = writeln!(f, "{} {msg}", utc(now()));
    }
}

/// `YYYY-MM-DD HH:MM:SSZ` from Unix seconds (days-to-civil, proleptic Gregorian).
fn utc(secs: u64) -> String {
    let days = (secs / 86400) as i64;
    let rem = secs % 86400;
    let z = days + 719468;
    let era = z.div_euclid(146097);
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + if m <= 2 { 1 } else { 0 };
    format!("{y:04}-{m:02}-{d:02} {:02}:{:02}:{:02}Z", rem / 3600, rem % 3600 / 60, rem % 60)
}

// ───────────── Windows Firewall ─────────────

/// An inbound rule for Glance on the sharing port, limited to Tailscale addresses
/// (100.64.0.0/10), so Windows doesn't ask and no other network is opened. Adding it needs
/// administrator rights: Windows shows its own prompt, once.
#[cfg(windows)]
mod firewall {
    const RULE: &str = "Glance screen sharing";

    fn ps_quote(s: &str) -> String {
        format!("'{}'", s.replace('\'', "''"))
    }

    async fn powershell(script: &str) -> Result<String, String> {
        crate::tailscale::run("powershell.exe", &["-NoProfile", "-NonInteractive", "-Command", script]).await
    }

    pub async fn ensure(port: u16, interactive: bool) -> Result<(), String> {
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        let exe = exe.to_string_lossy().to_string();
        // Does a matching rule exist? (Reading rules doesn't need administrator rights.)
        let check = format!(
            "$r = Get-NetFirewallRule -DisplayName {rule} -ErrorAction SilentlyContinue | Select-Object -First 1; \
             if ($r) {{ ($r | Get-NetFirewallPortFilter).LocalPort; ($r | Get-NetFirewallApplicationFilter).Program }}",
            rule = ps_quote(RULE)
        );
        let out = powershell(&check).await.unwrap_or_default();
        let mut lines = out.lines().map(str::trim);
        if lines.next() == Some(port.to_string().as_str()) && lines.next().is_some_and(|p| p.eq_ignore_ascii_case(&exe)) {
            return Ok(());
        }
        if !interactive {
            return Err("no firewall rule yet; it's added when sharing is turned on in Settings".into());
        }
        let add = format!(
            "Remove-NetFirewallRule -DisplayName {rule} -ErrorAction SilentlyContinue; \
             New-NetFirewallRule -DisplayName {rule} -Direction Inbound -Action Allow -Protocol TCP \
             -LocalPort {port} -RemoteAddress 100.64.0.0/10 -Program {exe} | Out-Null",
            rule = ps_quote(RULE),
            exe = ps_quote(&exe),
        );
        // Run elevated: Windows asks the user for permission.
        let elevate = format!(
            "Start-Process powershell.exe -Verb RunAs -Wait -WindowStyle Hidden -ArgumentList '-NoProfile','-Command',{}",
            ps_quote(&add)
        );
        powershell(&elevate).await.map(|_| ()).map_err(|e| format!("couldn't add the firewall rule: {e}"))
    }
}

// ───────────── VNC password (credential store) ─────────────

#[cfg(any(windows, target_os = "macos"))]
fn password_entry() -> Option<keyring::Entry> {
    keyring::Entry::new("Glance sharing", "vnc").ok()
}
#[cfg(any(windows, target_os = "macos"))]
fn password_get() -> Option<String> {
    password_entry()?.get_password().ok()
}
#[cfg(any(windows, target_os = "macos"))]
fn password_set(pw: Option<&str>) -> Result<(), String> {
    let e = password_entry().ok_or("No credential store")?;
    match pw {
        Some(p) => e.set_password(p).map_err(|e| e.to_string()),
        None => {
            let _ = e.delete_credential();
            Ok(())
        }
    }
}
#[cfg(not(any(windows, target_os = "macos")))]
fn password_get() -> Option<String> {
    None
}
#[cfg(not(any(windows, target_os = "macos")))]
fn password_set(_: Option<&str>) -> Result<(), String> {
    Err("Saving a password isn't supported on this platform yet".into())
}

// ───────────── Commands ─────────────

#[tauri::command]
pub fn share_status(app: AppHandle) -> ShareStatus {
    let mut s = app.state::<Sharing>().status.lock().unwrap().clone();
    s.available = available();
    s
}

#[tauri::command]
pub fn share_settings(app: AppHandle) -> ShareSettings {
    background::settings(&app).share
}

/// Saves sharing settings. Turning sharing on for the first time also turns on start at
/// sign-in, so the computer stays reachable (the user can turn that off again).
#[tauri::command]
pub fn share_set(app: AppHandle, settings: ShareSettings) -> ShareStatus {
    let old = background::settings(&app).share;
    let mut new = settings;
    new.has_password = old.has_password;
    if new.port == 0 {
        new.port = DEFAULT_PORT;
    }
    if new.enabled && !old.autostart_offered {
        new.autostart_offered = true;
        background::enable_autostart(&app);
    }
    let restart = new.enabled != old.enabled || new.port != old.port || new.monitor != old.monitor;
    background::update_settings(&app, |s| s.share = new);
    if restart {
        apply(&app, true);
    }
    share_status(app)
}

#[tauri::command]
pub fn share_set_password(app: AppHandle, password: Option<String>) -> Result<(), String> {
    let pw = password.filter(|p| !p.is_empty());
    password_set(pw.as_deref())?;
    background::update_settings(&app, |s| s.share.has_password = pw.is_some());
    Ok(())
}

#[tauri::command]
pub fn share_answer(app: AppHandle, id: u64, allow: bool) {
    if let Some(tx) = app.state::<Sharing>().asks.lock().unwrap().remove(&id) {
        let _ = tx.send(allow);
    }
}

#[tauri::command]
pub fn share_disconnect(app: AppHandle, id: u64) {
    if let Some(s) = app.state::<Sharing>().sessions.lock().unwrap().remove(&id) {
        s.abort();
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MonitorInfo {
    index: usize,
    label: String,
}

#[tauri::command]
pub fn share_monitors() -> Vec<MonitorInfo> {
    #[cfg(windows)]
    {
        crate::host::win::monitors()
            .into_iter()
            .map(|m| MonitorInfo {
                index: m.index,
                label: format!("{}{} × {}", if m.primary { "Main · " } else { "" }, m.w, m.h),
            })
            .collect()
    }
    #[cfg(not(windows))]
    {
        Vec::new()
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn utc_dates() {
        assert_eq!(super::utc(0), "1970-01-01 00:00:00Z");
        assert_eq!(super::utc(1_798_000_000), "2026-12-23 04:26:40Z");
        assert_eq!(super::utc(951_782_400), "2000-02-29 00:00:00Z");
    }
}
