#[cfg(desktop)]
mod background;
mod diag;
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
    /// Open tabs, keyed by "window label:tab id": each window can hold several machines as tabs.
    tabs: Mutex<Tabs>,
    /// Last clipboard text exchanged, so we don't echo the remote clipboard back to it.
    clip_last: Arc<Mutex<String>>,
    /// Connection checks in flight (WI-004), beside the tabs and never touching them.
    diags: diag::Registry,
}

impl AppState {
    fn send(&self, label: &str, m: rfb::Out) {
        if let Some(s) = self.tabs.lock().unwrap().tabs.get(label).and_then(|t| t.session.as_ref()) {
            s.send(m);
        }
    }
    /// Ends a tab: its session, any try in flight (its cancel sender is dropped) and its record.
    fn end(&self, label: &str) {
        let gone = self.tabs.lock().unwrap().tabs.remove(label);
        drop(gone);
    }
    /// Ends every tab in a window (when it closes).
    fn end_window(&self, window: &str) {
        let gone = self.tabs.lock().unwrap().end_window(window);
        drop(gone);
    }
}

/// Automatic tries that may send the password to one endpoint between working sessions.
const MAX_AUTOMATIC_SENDS: u8 = 8;

/// What Rust keeps per tab, in memory only. Never a username or password.
#[derive(Default)]
struct TabState {
    /// Bumped by every `connect`: a try that finishes under an older one is dropped.
    gen: u64,
    /// Dropping (or firing) it cancels the try in flight.
    cancel: Option<tokio::sync::oneshot::Sender<()>>,
    session: Option<rfb::Session>,
    /// What an automatic try of this tab may reuse (the Q1 grant). Cleared on any result that
    /// isn't retryable.
    resume: Option<Resume>,
}

struct Resume {
    endpoint: String,
    /// The login this tab's one-time "Connect anyway" was given for.
    once_login: Option<rfb::trust::Login>,
}

/// The per-tab records, the per-endpoint count of password-sending automatic tries, and the
/// automatic tries in flight per endpoint (each may send, so each holds one of the 8 until it
/// finishes). The lock around it is never held across an await.
#[derive(Default)]
struct Tabs {
    tabs: HashMap<String, TabState>,
    sends: HashMap<String, u8>,
    in_flight: HashMap<String, u8>,
}

/// What `begin` hands the try.
struct Ticket {
    gen: u64,
    cancel: tokio::sync::oneshot::Receiver<()>,
    /// For an automatic try: the login it may reuse.
    resume: Option<rfb::trust::Login>,
}

impl Tabs {
    /// Starts a try for `label`. Refuses an automatic one (without touching anything) unless the
    /// tab has a record for this endpoint, its session has ended, and fewer than 8 automatic
    /// tries have sent the password there since the last working session.
    fn begin(&mut self, label: &str, endpoint: &str, automatic: bool) -> Result<Ticket, rfb::Failure> {
        let mut resume = None;
        if automatic {
            let refuse = |why: &str| Err(rfb::Failure::new(rfb::FailKind::NotResumable, why));
            let Some(tab) = self.tabs.get(label) else { return refuse("Glance can't reconnect this tab by itself.") };
            let Some(r) = tab.resume.as_ref().filter(|r| r.endpoint == endpoint) else {
                return refuse("Glance can't reconnect this tab by itself.");
            };
            if tab.session.as_ref().is_some_and(|s| !s.ended()) {
                return refuse("This tab is still connected.");
            }
            // Tries in flight count as sent until they finish, so tabs trying at the same time
            // can't go past the limit between them.
            let sent = self.sends.get(endpoint).copied().unwrap_or(0);
            let flying = self.in_flight.get(endpoint).copied().unwrap_or(0);
            if sent.saturating_add(flying) >= MAX_AUTOMATIC_SENDS {
                return refuse("Glance tried 8 times.");
            }
            resume = r.once_login;
            *self.in_flight.entry(endpoint.to_string()).or_default() += 1;
        }
        let tab = self.tabs.entry(label.to_string()).or_default();
        tab.gen += 1;
        let (tx, rx) = tokio::sync::oneshot::channel();
        // The old try (if any) is cancelled and the old session ends.
        tab.cancel = Some(tx);
        let old = tab.session.take();
        drop(old);
        Ok(Ticket { gen: tab.gen, cancel: rx, resume })
    }

    /// The end of a try (`connect` calls it for every try `begin` let start). The session is
    /// installed only if the tab still exists and no newer try started; otherwise it is dropped
    /// (closing the socket) and the result is `cancelled`.
    fn finish(
        &mut self,
        label: &str,
        gen: u64,
        endpoint: &str,
        automatic: bool,
        sent: bool,
        result: anyhow::Result<rfb::Session>,
    ) -> Result<(), rfb::Failure> {
        if automatic {
            if let Some(n) = self.in_flight.get_mut(endpoint) {
                *n = n.saturating_sub(1);
                if *n == 0 {
                    self.in_flight.remove(endpoint);
                }
            }
            if sent {
                let n = self.sends.entry(endpoint.to_string()).or_default();
                *n = n.saturating_add(1);
            }
        }
        let cancelled = || rfb::Failure::new(rfb::FailKind::Cancelled, "Cancelled.");
        let Some(tab) = self.tabs.get_mut(label).filter(|t| t.gen == gen) else {
            drop(result);
            return Err(cancelled());
        };
        tab.cancel = None;
        match result {
            Ok(session) => {
                if !automatic {
                    tab.resume = Some(Resume { endpoint: endpoint.to_string(), once_login: session.once });
                }
                // (An automatic success keeps the record it was made with.)
                tab.session = Some(session);
                self.sends.remove(endpoint);
                Ok(())
            }
            Err(e) => {
                let kind = rfb::kind_of(&e);
                let failure = match e.downcast::<rfb::Failure>() {
                    Ok(f) => f,
                    Err(e) => rfb::Failure::new(kind, format!("{e:#}")),
                };
                if kind == rfb::FailKind::Cancelled {
                    return Err(failure);
                }
                self.after_failure(label, endpoint, kind);
                Err(failure)
            }
        }
    }

    /// A live session of try `gen` ended with `kind`.
    fn ended(&mut self, label: &str, gen: u64, endpoint: &str, kind: rfb::FailKind) {
        if self.tabs.get(label).is_some_and(|t| t.gen == gen) {
            self.after_failure(label, endpoint, kind);
        }
    }

    /// Nothing that isn't retryable leaves a grant behind; a failed login or an identity problem
    /// clears it for every tab on that endpoint.
    fn after_failure(&mut self, label: &str, endpoint: &str, kind: rfb::FailKind) {
        use rfb::FailKind::*;
        if kind.retryable() {
            return;
        }
        if let Some(t) = self.tabs.get_mut(label) {
            t.resume = None;
        }
        if matches!(kind, LoginFailed | Untrusted | Downgrade | Tampered) {
            self.forget_endpoint(endpoint);
        }
    }

    /// No tab may resume to this endpoint any more (also after Forget server identity).
    fn forget_endpoint(&mut self, endpoint: &str) {
        for t in self.tabs.values_mut() {
            if t.resume.as_ref().is_some_and(|r| r.endpoint == endpoint) {
                t.resume = None;
            }
        }
    }

    /// Removes every tab of a window; the caller drops them outside the lock.
    fn end_window(&mut self, window: &str) -> Vec<TabState> {
        let prefix = format!("{window}:");
        let keys: Vec<_> = self.tabs.keys().filter(|k| k.starts_with(&prefix)).cloned().collect();
        keys.into_iter().filter_map(|k| self.tabs.remove(&k)).collect()
    }
}

/// An automatic try: nobody answered anything for it, so approvals from the page don't count;
/// only Rust's record may be reused (and only where Tailscale is confirmed to carry the socket,
/// see `rfb::start`).
fn automatic_opts(opts: &mut rfb::ConnectOptions, resume: Option<rfb::trust::Login>) {
    opts.trust = None;
    opts.unverified = None;
    opts.resume = resume;
}

/// `connect`'s error, as the page reads it: `message` is what the error string used to be (so
/// the trust markers still lead it), `kind` and `retryable` are Rust's.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct ConnectError {
    kind: rfb::FailKind,
    retryable: bool,
    message: String,
}

impl From<rfb::Failure> for ConnectError {
    fn from(f: rfb::Failure) -> Self {
        Self { kind: f.kind, retryable: f.kind.retryable(), message: f.message }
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

#[cfg(test)]
mod tab_state_tests {
    use super::*;
    use rfb::trust::Login;
    use rfb::{FailKind, Failure, Session};

    const EP: &str = "mac.tailnet:5900";

    /// A session owning a task that never ends, so tests can see whether it was dropped.
    fn session(once: Option<Login>, ended: bool) -> (Session, tokio::task::JoinHandle<()>) {
        let task = tokio::spawn(std::future::pending::<()>());
        (Session::for_test(once, ended, vec![task.abort_handle()]), task)
    }

    fn err(kind: FailKind) -> anyhow::Result<Session> {
        Err(Failure::new(kind, "x").into())
    }

    /// A manual connect that worked, with the tab's one-time answer for `once`.
    fn connected(t: &mut Tabs, label: &str, once: Option<Login>, ended: bool) {
        let k = t.begin(label, EP, false).unwrap();
        t.finish(label, k.gen, EP, false, true, Ok(session(once, ended).0)).unwrap();
    }

    /// Whether an automatic try is refused. One that starts is finished at once (as `connect`
    /// always does), giving its place back.
    fn refused(t: &mut Tabs, label: &str) -> bool {
        match t.begin(label, EP, true) {
            Err(f) => f.kind == FailKind::NotResumable,
            Ok(k) => {
                let _ = t.finish(label, k.gen, EP, true, false, err(FailKind::Cancelled));
                false
            }
        }
    }

    /// SEC-5 / W-04: a try that finishes after its tab went away, or after a newer try, is
    /// dropped and never installed; a dropped sender cancels; closing a window clears its tabs.
    #[tokio::test]
    async fn tab_state_cancel() {
        let mut t = Tabs::default();
        // Finish after the tab was removed (closed while connecting, hidden to the tray).
        let k = t.begin("w:1", EP, false).unwrap();
        let removed = t.tabs.remove("w:1");
        drop(removed);
        assert!(k.cancel.await.is_err(), "the dropped sender cancels the try in flight");
        let (s, task) = session(None, false);
        let r = t.finish("w:1", k.gen, EP, false, false, Ok(s));
        assert!(matches!(r, Err(Failure { kind: FailKind::Cancelled, .. })));
        assert!(!t.tabs.contains_key("w:1"), "no record recreated");
        assert!(task.await.unwrap_err().is_cancelled(), "the late session was dropped");

        // A newer try for the same tab: the older one is cancelled and its session dropped.
        let old = t.begin("w:2", EP, false).unwrap();
        let new = t.begin("w:2", EP, false).unwrap();
        assert!(old.cancel.await.is_err(), "the newer try cancels the older one");
        let (s, task) = session(None, false);
        assert!(t.finish("w:2", old.gen, EP, false, false, Ok(s)).is_err());
        assert!(t.tabs["w:2"].session.is_none());
        assert!(task.await.unwrap_err().is_cancelled());
        t.finish("w:2", new.gen, EP, false, false, Ok(session(None, false).0)).unwrap();
        assert!(t.tabs["w:2"].session.is_some());

        // A window closing removes its tabs only.
        let _a = t.begin("x:1", EP, false).unwrap();
        let _b = t.begin("w:3", EP, false).unwrap();
        let gone = t.end_window("w");
        assert_eq!(gone.len(), 2);
        assert_eq!(t.tabs.keys().collect::<Vec<_>>(), ["x:1"]);
    }

    /// SEC-3, SEC-4: Rust stops automatic tries by itself.
    #[tokio::test]
    async fn tab_state_stops_resuming() {
        let mut t = Tabs::default();
        // No record: refused, and none created.
        assert!(refused(&mut t, "w:9"));
        assert!(!t.tabs.contains_key("w:9"));

        // Two tabs on the same machine; A's session is still live: refused.
        connected(&mut t, "w:a", Some(Login::Ard), false);
        connected(&mut t, "w:b", Some(Login::Ard), true);
        assert!(refused(&mut t, "w:a"), "a live session is never replaced by an automatic try");
        // A's session ends: an automatic try may reuse the one-time answer.
        connected(&mut t, "w:a", Some(Login::Ard), true);
        let k = t.begin("w:a", EP, true).unwrap();
        assert_eq!(k.resume, Some(Login::Ard));
        // Another endpoint for the same tab: refused.
        assert!(matches!(t.begin("w:a", "other:5900", true), Err(Failure { kind: FailKind::NotResumable, .. })));
        // That try fails its login: A and B (same endpoint) may not try by themselves any more.
        assert!(t.finish("w:a", k.gen, EP, true, true, err(FailKind::LoginFailed)).is_err());
        assert!(refused(&mut t, "w:a") && refused(&mut t, "w:b"));

        // Each of the four endpoint-wide kinds clears every tab; others only the tab itself.
        for kind in [FailKind::Untrusted, FailKind::Downgrade, FailKind::Tampered] {
            connected(&mut t, "w:a", None, true);
            connected(&mut t, "w:b", None, true);
            let k = t.begin("w:a", EP, true).unwrap();
            let _ = t.finish("w:a", k.gen, EP, true, false, err(kind));
            assert!(refused(&mut t, "w:a") && refused(&mut t, "w:b"), "{kind:?}");
        }
        for kind in [FailKind::Refused, FailKind::Unverified, FailKind::Protocol, FailKind::Other] {
            connected(&mut t, "w:a", None, true);
            connected(&mut t, "w:b", None, true);
            let k = t.begin("w:a", EP, true).unwrap();
            let _ = t.finish("w:a", k.gen, EP, true, false, err(kind));
            assert!(refused(&mut t, "w:a") && !refused(&mut t, "w:b"), "{kind:?}");
        }
        // A live session that ends with a kind that isn't retryable clears it too.
        connected(&mut t, "w:a", None, true);
        let gen = t.tabs["w:a"].gen;
        t.ended("w:a", gen, EP, FailKind::Closed);
        assert!(!refused(&mut t, "w:a"), "a clean close stays retryable");
        t.ended("w:a", t.tabs["w:a"].gen, EP, FailKind::LoginFailed);
        assert!(refused(&mut t, "w:a") && refused(&mut t, "w:b"));

        // At most 8 password-sending automatic tries between working sessions.
        connected(&mut t, "w:c", Some(Login::Vnc), true);
        for _ in 0..MAX_AUTOMATIC_SENDS {
            let k = t.begin("w:c", EP, true).unwrap();
            let _ = t.finish("w:c", k.gen, EP, true, true, err(FailKind::Dropped));
        }
        assert!(refused(&mut t, "w:c"), "the 9th sending try");
        // Tries that never sent the password don't count; a working session resets the count.
        t.sends.insert(EP.into(), MAX_AUTOMATIC_SENDS - 1);
        let k = t.begin("w:c", EP, true).unwrap();
        let _ = t.finish("w:c", k.gen, EP, true, false, err(FailKind::Unreachable));
        let k = t.begin("w:c", EP, true).unwrap();
        t.finish("w:c", k.gen, EP, true, true, Ok(session(None, true).0)).unwrap();
        assert!(!t.sends.contains_key(EP));
        assert!(!t.in_flight.contains_key(EP), "every finished try gave its place back");
        assert_eq!(t.tabs["w:c"].resume.as_ref().unwrap().once_login, Some(Login::Vnc), "kept from before");
        // A cancelled automatic try that had sent the password still counts.
        let k = t.begin("w:c", EP, true).unwrap();
        t.tabs.remove("w:c");
        let _ = t.finish("w:c", k.gen, EP, true, true, err(FailKind::Cancelled));
        assert_eq!(t.sends[EP], 1);

        // Forget server identity: no tab may resume to that endpoint.
        connected(&mut t, "w:d", None, true);
        t.forget_endpoint(EP);
        assert!(refused(&mut t, "w:d"));
    }

    /// SEC-3 (C-1): tabs trying the same machine at once share the 8. A try in flight holds its
    /// place until it finishes, however it ends.
    #[tokio::test]
    async fn parallel_tries_share_the_limit() {
        let mut t = Tabs::default();
        connected(&mut t, "w:a", Some(Login::Ard), true);
        connected(&mut t, "w:b", Some(Login::Ard), true);
        t.sends.insert(EP.into(), MAX_AUTOMATIC_SENDS - 1);
        let a = t.begin("w:a", EP, true).unwrap();
        assert!(refused(&mut t, "w:b"), "the 8th place is taken by A's try");
        // A ends without sending: its place is free again.
        let _ = t.finish("w:a", a.gen, EP, true, false, err(FailKind::Unreachable));
        let b = t.begin("w:b", EP, true).unwrap();
        assert!(refused(&mut t, "w:a"));
        // B is cancelled after sending: it counts, and the limit is reached for good.
        t.tabs.remove("w:b");
        let _ = t.finish("w:b", b.gen, EP, true, true, err(FailKind::Cancelled));
        assert_eq!(t.sends[EP], MAX_AUTOMATIC_SENDS);
        assert!(!t.in_flight.contains_key(EP));
        assert!(refused(&mut t, "w:a"));
        // Manual connects never take a place.
        connected(&mut t, "w:c", None, true);
        assert!(!t.in_flight.contains_key(EP));
    }

    /// SEC-4: an automatic try carries no approval from the page.
    #[test]
    fn automatic_try_drops_page_approvals() {
        let mut opts: rfb::ConnectOptions = serde_json::from_value(serde_json::json!({
            "host": "mac", "port": 5900, "username": "alice", "password": "s3cret", "quality": "balanced",
            "trust": "AA:BB", "unverified": { "login": "ard", "remember": true }, "automatic": true,
            "tailnet": true, "resume": "ard"
        }))
        .unwrap();
        assert!(opts.automatic);
        assert!(!opts.tailnet && opts.resume.is_none(), "the page can't set these");
        automatic_opts(&mut opts, Some(Login::Vnc));
        assert!(opts.trust.is_none() && opts.unverified.is_none());
        assert_eq!(opts.resume, Some(Login::Vnc));
    }
}

#[cfg(test)]
mod diagnose_tests {
    use super::*;
    use diag::fake::{Fake, Server};
    use rfb::trust::Login;
    use rfb::FailKind;

    const EP: &str = "100.101.102.103:5900";

    /// Everything WI-003 keeps per tab and per endpoint, comparable.
    fn snapshot(t: &Tabs) -> Vec<String> {
        let mut v: Vec<String> = t
            .tabs
            .iter()
            .map(|(k, s)| {
                let resume = s.resume.as_ref().map(|r| (r.endpoint.clone(), r.once_login));
                format!("{k} gen={} cancel={} session={} resume={resume:?}", s.gen, s.cancel.is_some(), s.session.is_some())
            })
            .collect();
        v.extend(t.sends.iter().map(|(k, n)| format!("sends {k}={n}")));
        v.extend(t.in_flight.iter().map(|(k, n)| format!("in_flight {k}={n}")));
        v.sort();
        v
    }

    /// SEC-10 (FR-7): a check never touches the tabs' records, generations, send counts or tries
    /// in flight, whatever the original failure says (tampered, loginFailed).
    #[tokio::test]
    async fn diagnose_leaves_tabs() {
        let state = AppState::default();
        {
            let mut t = state.tabs.lock().unwrap();
            let k = t.begin("main:1", EP, false).unwrap();
            let s = rfb::Session::for_test(Some(Login::Ard), true, vec![]);
            t.finish("main:1", k.gen, EP, false, true, Ok(s)).unwrap();
            t.sends.insert(EP.into(), 3);
            let _flying = t.begin("main:1", EP, true).unwrap(); // an automatic try in flight
            assert_eq!(t.in_flight[EP], 1);
        }
        let before = snapshot(&state.tabs.lock().unwrap());
        for prior in [Some(FailKind::Tampered), Some(FailKind::LoginFailed), Some(FailKind::Untrusted), None] {
            for server in [Server::Says(diag::fake::hello_types(&[30, 2])), Server::Refuses(std::io::ErrorKind::ConnectionRefused)] {
                let fake = Fake { server, ..Default::default() };
                let ask = diag::Ask { run: 7, host: "100.101.102.103".into(), port: 5900, username_set: true, prior };
                let meta = diag::Meta::now("0.3.0");
                let r = diag::diagnose(&state.diags, "main", ask, &fake, diag::Limits::default(), &meta, &|_| {}).await;
                assert!(r.is_ok());
                assert_eq!(snapshot(&state.tabs.lock().unwrap()), before, "{prior:?}");
            }
        }
    }

    /// SEC-8: one window can't cancel another window's check.
    #[tokio::test]
    async fn diagnose_cancel_scoped_to_window() {
        let state = std::sync::Arc::new(AppState::default());
        let fake = std::sync::Arc::new(Fake { server: Server::Hangs, ..Default::default() });
        let start = |window: &'static str| {
            let (state, fake) = (state.clone(), fake.clone());
            tokio::spawn(async move {
                let ask = diag::Ask { run: 1, host: "100.101.102.103".into(), port: 5900, username_set: false, prior: None };
                let meta = diag::Meta::now("0.3.0");
                diag::diagnose(&state.diags, window, ask, &*fake, diag::Limits::default(), &meta, &|_| {}).await
            })
        };
        let (a, b) = (start("w1"), start("w2"));
        while state.diags.live() < 2 {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        state.diags.cancel("w2", 1);
        assert_eq!(b.await.unwrap().unwrap_err().code, "cancelled");
        tokio::time::sleep(Duration::from_millis(50)).await;
        assert!(!a.is_finished(), "w1's run with the same id carries on");
        assert_eq!(state.diags.live(), 1);
        state.diags.end_window("w1");
        assert_eq!(a.await.unwrap().unwrap_err().code, "cancelled");
        assert_eq!(state.diags.live(), 0);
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
) -> Result<(), ConnectError> {
    let label = key_for(&webview, sid);
    let endpoint = rfb::trust::endpoint(&opts.host, opts.port);
    let automatic = opts.automatic;
    let mut opts = opts;
    let ticket = state.tabs.lock().unwrap().begin(&label, &endpoint, automatic)?;
    if automatic {
        automatic_opts(&mut opts, ticket.resume);
    }

    let sink: rfb::Sink = Arc::new(move |bytes| {
        let _ = on_event.send(InvokeResponseBody::Raw(bytes));
    });
    let last = state.clip_last.clone();
    let clip: rfb::ClipSink = Arc::new(move |text: String| {
        clipboard::set(&text);
        *last.lock().unwrap() = clipboard::get().unwrap_or(text);
    });
    let on_end: rfb::OnEnd = {
        let app = webview.app_handle().clone();
        let (label, endpoint, gen) = (label.clone(), endpoint.clone(), ticket.gen);
        Arc::new(move |kind| app.state::<AppState>().tabs.lock().unwrap().ended(&label, gen, &endpoint, kind))
    };

    let phase = Arc::new(rfb::Phase::default());
    let result = tokio::select! {
        r = rfb::start(opts, sink, clip, on_end, &tailscale::CliProbe, phase.clone()) => r,
        // Fired or dropped (Stop, tab closed, window closed, a newer try): the socket is dropped.
        _ = ticket.cancel => Err(rfb::Failure::new(rfb::FailKind::Cancelled, "Cancelled.").into()),
    };
    let done = state.tabs.lock().unwrap().finish(&label, ticket.gen, &endpoint, automatic, phase.sent(), result);
    done.map_err(ConnectError::from)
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

/// The connection check (WI-004): nine stages for one host and port, sent through `on_stage` as
/// they are decided. No credential can be passed in; Rust validates the host and port.
#[tauri::command]
#[allow(clippy::too_many_arguments)]
async fn diagnose(
    state: State<'_, AppState>,
    webview: Webview,
    run: u32,
    host: String,
    port: u16,
    username_set: bool,
    prior: Option<rfb::FailKind>,
    on_stage: Channel<diag::StageEvent>,
) -> Result<diag::Report, diag::DiagError> {
    let window = webview.window().label().to_string();
    let meta = diag::Meta::now(&webview.app_handle().package_info().version.to_string());
    let emit = move |e: diag::StageEvent| {
        let _ = on_stage.send(e);
    };
    let ask = diag::Ask { run, host, port, username_set, prior };
    diag::diagnose(&state.diags, &window, ask, &diag::RealEnv, diag::Limits::default(), &meta, &emit).await
}

/// Cancels this window's check `run` (unknown: nothing happens).
#[tauri::command]
fn diagnose_cancel(state: State<'_, AppState>, webview: Webview, run: u32) {
    state.diags.cancel(webview.window().label(), run);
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
fn forget_server_identity(state: State<'_, AppState>, host: String, port: u16) -> Result<(), String> {
    let host = host.trim();
    if host.is_empty() || host.len() > 255 || host.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return Err("That isn't a valid host name or address.".into());
    }
    let endpoint = rfb::trust::endpoint(host, port);
    state.tabs.lock().unwrap().forget_endpoint(&endpoint);
    rfb::trust::forget(&endpoint)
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
            tauri::WindowEvent::Destroyed => {
                let state = window.state::<AppState>();
                state.end_window(window.label());
                state.diags.end_window(window.label());
            }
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
            forget_server_identity,
            diagnose,
            diagnose_cancel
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
