//! RFB (VNC) client session: handshake, auth, and the update loop.

pub(crate) mod auth;
pub(crate) mod batch;
pub(crate) mod decode;
pub(crate) mod io;
pub(crate) mod probe;
pub(crate) mod secure;
pub mod trust;

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use tokio::io::{AsyncRead, AsyncWrite, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::sync::mpsc;
use tokio::task::AbortHandle;

use batch::*;
use decode::Decoders;
use io::Rd;

pub type BoxR = Box<dyn AsyncRead + Unpin + Send>;
pub type BoxW = Box<dyn AsyncWrite + Unpin + Send>;

/// Receives binary UI events (see `batch.rs` for the format).
pub type Sink = Arc<dyn Fn(Vec<u8>) + Send + Sync>;
/// Receives clipboard text from the remote machine.
pub type ClipSink = Arc<dyn Fn(String) + Send + Sync>;

#[derive(Debug, Clone, Copy, Deserialize, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum Quality {
    /// Lossless (ZRLE first). Best on LAN / fast links.
    Sharp,
    /// Tight with high-quality JPEG for photo-like areas.
    Balanced,
    /// Tight with stronger JPEG + compression for slow links.
    Smooth,
}

#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConnectOptions {
    pub host: String,
    pub port: u16,
    #[serde(default)]
    pub username: String,
    #[serde(default)]
    pub password: String,
    pub quality: Quality,
    /// The server identity (fingerprint) the person has just approved, for encrypted logins.
    #[serde(default)]
    pub trust: Option<String>,
    /// The person's answer to the warning before a login without server identity.
    #[serde(default)]
    pub unverified: Option<trust::Proceed>,
    /// An automatic reconnect (nobody pressed anything). Rust then ignores `trust` and
    /// `unverified` and decides itself what may be reused (see `lib.rs` and `start_over`).
    #[serde(default)]
    pub automatic: bool,
    /// Whether the connected address is a Tailscale one. Set from the socket, never by the app.
    /// On an automatic try: only when Tailscale is confirmed to carry this socket.
    #[serde(skip)]
    pub tailnet: bool,
    /// The login this tab's "Connect anyway" was given for, reused on an automatic try (only
    /// with `tailnet`). Set by Rust from its own record, never by the app.
    #[serde(skip)]
    pub resume: Option<trust::Login>,
}

/// Never prints the password (or the username, which is half a login).
impl std::fmt::Debug for ConnectOptions {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ConnectOptions")
            .field("host", &self.host)
            .field("port", &self.port)
            .field("username", &if self.username.is_empty() { "" } else { "[hidden]" })
            .field("password", &"[hidden]")
            .field("quality", &self.quality)
            .field("trust", &self.trust)
            .field("unverified", &self.unverified)
            .field("automatic", &self.automatic)
            .field("tailnet", &self.tailnet)
            .field("resume", &self.resume)
            .finish()
    }
}

// ───────────── Failure kinds ─────────────

/// Why a connection or session ended. Set where the failure happens, never read from text a
/// server sent; Rust alone decides what is `retryable`. The number is the byte in `CLOSED`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum FailKind {
    /// Anything not classified: not retried.
    Other = 0,
    /// TCP error or timeout, a name that doesn't resolve, or Tailscale not carrying the socket.
    Unreachable = 1,
    /// The connection broke (reset, end of stream mid-message).
    Dropped = 2,
    /// The server closed the session cleanly.
    Closed = 3,
    /// The login took too long, before the password was sent or after it was accepted.
    LoginTimeout = 4,
    /// The connection went silent (watchdog).
    Silent = 5,
    /// Wrong username or password, or anything between sending the password and its answer.
    LoginFailed = 10,
    /// A new or changed server identity.
    Untrusted = 11,
    /// A login without server identity that nobody approved (for this try).
    Unverified = 12,
    /// A server that proved its identity before no longer offers a login that does.
    Downgrade = 13,
    /// The server refused the connection.
    Refused = 14,
    /// The encrypted stream failed its integrity check.
    Tampered = 15,
    /// The server needs a login Glance wasn't given.
    NeedsLogin = 16,
    /// Not VNC, or not VNC Glance speaks.
    Protocol = 17,
    /// The tab stopped the try (Stop, close, a newer try).
    Cancelled = 20,
    /// An automatic try Rust won't make (no record, a session still live, too many tries).
    NotResumable = 21,
}

impl FailKind {
    /// Whether an automatic reconnect may try again after this.
    pub fn retryable(self) -> bool {
        matches!(self, Self::Unreachable | Self::Dropped | Self::Closed | Self::LoginTimeout | Self::Silent)
    }
    pub fn byte(self) -> u8 {
        self as u8
    }
}

/// A failure with its kind, set at the place it happened. `message` is for the person (it may
/// quote a server's reason) and is never built from `ConnectOptions`.
#[derive(Debug)]
pub struct Failure {
    pub kind: FailKind,
    pub message: String,
}

impl Failure {
    pub fn new(kind: FailKind, message: impl Into<String>) -> Self {
        Self { kind, message: message.into() }
    }
}

impl std::fmt::Display for Failure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for Failure {}

/// An error of the given kind.
pub(crate) fn fail(kind: FailKind, message: impl Into<String>) -> anyhow::Error {
    Failure::new(kind, message).into()
}

/// The kind of an error: a `Failure`'s own kind, then the trust questions, then the I/O kinds
/// that mean the connection broke. Anything else is `Other` (not retried). Never looks at text.
pub fn kind_of(e: &anyhow::Error) -> FailKind {
    if let Some(f) = e.chain().find_map(|c| c.downcast_ref::<Failure>()) {
        return f.kind;
    }
    if e.chain().any(|c| c.is::<trust::Untrusted>()) {
        return FailKind::Untrusted;
    }
    if e.chain().any(|c| c.is::<trust::Unverified>()) {
        return FailKind::Unverified;
    }
    if e.chain().any(tls_record_failed) {
        return FailKind::Tampered;
    }
    use std::io::ErrorKind::*;
    let broke = |c: &(dyn std::error::Error + 'static)| {
        c.downcast_ref::<std::io::Error>()
            .is_some_and(|io| matches!(io.kind(), UnexpectedEof | ConnectionReset | ConnectionAborted | BrokenPipe | TimedOut | NotConnected))
    };
    if e.chain().any(broke) {
        return FailKind::Dropped;
    }
    FailKind::Other
}

/// A TLS record that failed its integrity check, here or at the server (VeNCrypt). rustls
/// hands it over inside an `io::Error`; it is told apart by type, never by its words.
fn tls_record_failed(c: &(dyn std::error::Error + 'static)) -> bool {
    use rustls::{AlertDescription as A, Error as E};
    let Some(inner) = c.downcast_ref::<std::io::Error>().and_then(|io| io.get_ref()) else { return false };
    matches!(
        inner.downcast_ref::<E>(),
        Some(E::DecryptError | E::AlertReceived(A::BadRecordMac | A::DecryptError))
    )
}

/// Whether the socket (or the TLS or decryption layer on it) failed: any `io::Error` in the chain.
fn transport_failed(e: &anyhow::Error) -> bool {
    e.chain().any(|c| c.is::<std::io::Error>())
}

/// How far a login got: once anything derived from the password has been written (`sent`),
/// nothing is retried until the server has accepted it (`accepted`). `tampered` is set by the
/// decryption task when a message fails its integrity check, `lost` when the socket under it
/// failed (it then closes the plaintext side, which would otherwise read as a clean close).
#[derive(Default)]
pub struct Phase {
    sent: AtomicBool,
    accepted: AtomicBool,
    tampered: AtomicBool,
    lost: AtomicBool,
}

impl Phase {
    /// Called immediately before the first write of password-derived bytes.
    pub(crate) fn mark_sent(&self) {
        self.sent.store(true, Ordering::SeqCst);
    }
    pub(crate) fn mark_accepted(&self) {
        self.accepted.store(true, Ordering::SeqCst);
    }
    pub(crate) fn mark_tampered(&self) {
        self.tampered.store(true, Ordering::SeqCst);
    }
    pub fn sent(&self) -> bool {
        self.sent.load(Ordering::SeqCst)
    }
    pub fn accepted(&self) -> bool {
        self.accepted.load(Ordering::SeqCst)
    }
    pub fn tampered(&self) -> bool {
        self.tampered.load(Ordering::SeqCst)
    }
    pub(crate) fn mark_lost(&self) {
        self.lost.store(true, Ordering::SeqCst);
    }
    pub fn lost(&self) -> bool {
        self.lost.load(Ordering::SeqCst)
    }
    /// Between sending the password and the server's answer.
    fn awaiting_answer(&self) -> bool {
        self.sent() && !self.accepted()
    }
}

const NO_ANSWER: &str = "The machine stopped answering after your password was sent.";

/// The kind and message a failed connection attempt ends with, given how far the login got.
fn attempt_failure(e: anyhow::Error, phase: &Phase) -> anyhow::Error {
    let kind = kind_of(&e);
    if phase.awaiting_answer() {
        // Nothing between sending the password and the answer is retried (lockout, and a server
        // that stalls on purpose would collect it again and again).
        return if kind == FailKind::LoginFailed { e } else { fail(FailKind::LoginFailed, NO_ANSWER) };
    }
    if phase.tampered() && kind != FailKind::Tampered {
        return fail(FailKind::Tampered, "The encrypted connection was tampered with or got out of step.");
    }
    e
}

/// Time limits; the defaults are the product's, tests shorten them.
#[derive(Clone, Copy)]
pub struct Limits {
    /// Version, security, login, ClientInit and ServerInit.
    pub handshake: Duration,
    pub liveness: Liveness,
}

impl Default for Limits {
    fn default() -> Self {
        Self { handshake: Duration::from_secs(45), liveness: Liveness::default() }
    }
}

/// The watchdog (FR-9): after `probe` without a byte from the server, ask for a 1×1 update;
/// after `silent`, the session is over. Checked every `tick`.
#[derive(Clone, Copy)]
pub struct Liveness {
    pub tick: Duration,
    pub probe: Duration,
    pub silent: Duration,
}

impl Default for Liveness {
    fn default() -> Self {
        Self { tick: Duration::from_secs(2), probe: Duration::from_secs(12), silent: Duration::from_secs(25) }
    }
}

/// Told how a live session ended, before `CLOSED` is sent.
pub type OnEnd = Arc<dyn Fn(FailKind) + Send + Sync>;

pub enum Out {
    Pointer { mask: u8, x: u16, y: u16 },
    Key { down: bool, keysym: u32 },
    CutText(String),
    Request { incremental: bool, w: u16, h: u16 },
}

#[derive(Default)]
struct Stats {
    frames: AtomicU64,
    bytes: AtomicU64,
    closed: AtomicBool,
}

pub struct Session {
    tx: mpsc::UnboundedSender<Out>,
    tasks: Vec<AbortHandle>,
    stats: Arc<Stats>,
    /// The login this connection sent on the person's one-time "Connect anyway", if any: what an
    /// automatic reconnect of this tab may reuse (Rust keeps it, see `lib.rs`).
    pub once: Option<trust::Login>,
}

impl Session {
    pub fn send(&self, m: Out) {
        let _ = self.tx.send(m);
    }
    /// The session has ended (its `CLOSED` was sent).
    pub fn ended(&self) -> bool {
        self.stats.closed.load(Ordering::SeqCst)
    }
    /// A session with no connection behind it, owning `tasks` (tests of the records in `lib.rs`).
    #[cfg(test)]
    pub fn for_test(once: Option<trust::Login>, ended: bool, tasks: Vec<AbortHandle>) -> Self {
        let stats = Arc::new(Stats::default());
        stats.closed.store(ended, Ordering::SeqCst);
        Self { tx: mpsc::unbounded_channel().0, tasks, stats, once }
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        for t in &self.tasks {
            t.abort();
        }
    }
}

/// Asks the local Tailscale for its own state (`tailscale status`); `None` when that can't be
/// told (no CLI, error, too slow, unexpected output). A trait so tests can stand in for it.
pub trait TailscaleProbe: Send + Sync {
    fn self_status(&self) -> std::pin::Pin<Box<dyn std::future::Future<Output = Option<trust::SelfStatus>> + Send + '_>>;
}

const MOBILE: bool = cfg!(any(target_os = "android", target_os = "ios"));

/// Connects to `opts.host:opts.port` and runs a session. `phase` tells the caller afterwards
/// whether the password was sent.
pub async fn start(
    opts: ConnectOptions,
    sink: Sink,
    clip: ClipSink,
    on_end: OnEnd,
    probe: &dyn TailscaleProbe,
    phase: Arc<Phase>,
) -> Result<Session> {
    let target = format!("{}:{}", opts.host, opts.port);
    // TCP connect and the Tailscale check share the 10 s.
    let connected = tokio::time::timeout(Duration::from_secs(10), async {
        let stream = TcpStream::connect((opts.host.as_str(), opts.port))
            .await
            .map_err(|e| fail(FailKind::Unreachable, format!("Couldn't reach {target}: {e}")))?;
        stream.set_nodelay(true)?;
        let (peer, local) = match (stream.peer_addr(), stream.local_addr()) {
            (Ok(p), Ok(l)) => (Some(p.ip()), Some(l.ip())),
            _ => (None, None),
        };
        let tailnet = tailnet_for(&opts, peer, local, probe, MOBILE).await?;
        Ok::<_, anyhow::Error>((stream, tailnet))
    })
    .await
    .map_err(|_| fail(FailKind::Unreachable, format!("Timed out reaching {target}. Is the machine online and Screen Sharing on?")))?;
    let (stream, tailnet) = connected?;
    let mut opts = opts;
    opts.tailnet = tailnet;
    let (r, w) = stream.into_split();
    start_on_with(Box::new(r), Box::new(w), opts, sink, clip, on_end, phase, Limits::default()).await
}

/// Whether this socket counts as a Tailscale one for the login rules, decided before a byte is
/// read or written. Manual connects: the peer address is in Tailscale's ranges (as before). An
/// automatic try to such an address: only when Tailscale is confirmed to carry the socket; when
/// it demonstrably doesn't, the try ends here as `unreachable` (retryable) with nothing sent.
async fn tailnet_for(
    opts: &ConnectOptions,
    peer: Option<std::net::IpAddr>,
    local: Option<std::net::IpAddr>,
    probe: &dyn TailscaleProbe,
    mobile: bool,
) -> Result<bool> {
    let (Some(peer), Some(local)) = (peer, local) else { return Ok(false) };
    let in_range = trust::is_tailnet(peer);
    if !opts.automatic || !in_range {
        return Ok(in_range);
    }
    let status = if mobile { None } else { probe.self_status().await };
    match trust::carriage(peer, local, status.as_ref(), mobile) {
        trust::Carriage::Confirmed => Ok(true),
        trust::Carriage::Unknown => Ok(false),
        trust::Carriage::NotCarried => Err(fail(FailKind::Unreachable, "This connection isn't going through Tailscale right now.")),
    }
}

/// Like `start`, over streams that are already connected to `peer` from `local` (tests drive it
/// with a fake server and made-up addresses).
#[cfg(test)]
#[allow(clippy::too_many_arguments)]
async fn start_over(
    r: BoxR,
    w: BoxW,
    peer: std::net::IpAddr,
    local: std::net::IpAddr,
    opts: ConnectOptions,
    probe: &dyn TailscaleProbe,
    mobile: bool,
    phase: Arc<Phase>,
) -> Result<Session> {
    let mut opts = opts;
    opts.tailnet = tailnet_for(&opts, Some(peer), Some(local), probe, mobile).await?;
    start_on_with(r, w, opts, Arc::new(|_| {}), Arc::new(|_| {}), Arc::new(|_| {}), phase, Limits::default()).await
}

/// Run a session over any byte stream (split out so tests can drive it with a fake server).
#[cfg(test)]
pub async fn start_on(r: BoxR, w: BoxW, opts: ConnectOptions, sink: Sink, clip: ClipSink) -> Result<Session> {
    start_on_with(r, w, opts, sink, clip, Arc::new(|_| {}), Arc::new(Phase::default()), Limits::default()).await
}

#[allow(clippy::too_many_arguments)]
pub async fn start_on_with(
    r: BoxR,
    w: BoxW,
    opts: ConnectOptions,
    sink: Sink,
    clip: ClipSink,
    on_end: OnEnd,
    phase: Arc<Phase>,
    limits: Limits,
) -> Result<Session> {
    // Every byte read from the socket is noted, for the watchdog.
    let epoch = Instant::now();
    let seen = Arc::new(AtomicU64::new(0));
    let r: BoxR = Box::new(io::Activity::new(r, epoch, seen.clone()));

    // Version, security, login, ClientInit and ServerInit, all inside one limit.
    let setup = async {
        let (mut rd, mut w, crypto_tasks, once) = handshake(Rd::new(r), w, &opts, &phase).await?;
        // ClientInit (shared: don't kick other viewers) → ServerInit.
        w.write_all(&[1]).await?;
        let width = rd.u16().await?;
        let height = rd.u16().await?;
        rd.skip(16).await?; // server's native pixel format; we override it below
        let name_len = rd.u32().await? as usize;
        if name_len > 1 << 20 {
            return Err(fail(FailKind::Protocol, "Server sent an invalid desktop name"));
        }
        let name = String::from_utf8_lossy(&rd.bytes(name_len).await?).into_owned();
        Ok::<_, anyhow::Error>((rd, w, crypto_tasks, once, width, height, name))
    };
    let result = match tokio::time::timeout(limits.handshake, setup).await {
        Ok(r) => r,
        Err(_) => Err(fail(FailKind::LoginTimeout, "Timed out while logging in")),
    };
    let (rd, mut w, crypto_tasks, once, width, height, name) = result.map_err(|e| attempt_failure(e, &phase))?;

    let mut init = set_pixel_format();
    init.extend(set_encodings(opts.quality));
    fb_request(&mut init, false, width, height);
    w.write_all(&init).await?;
    w.flush().await?;

    sink(init_event(width, height, &name));

    let stats = Arc::new(Stats::default());
    let (tx, rx) = mpsc::unbounded_channel();
    let writer = tokio::spawn(async move {
        let _ = writer_loop(w, rx).await;
    });
    let ticker = tokio::spawn(stats_loop(stats.clone(), sink.clone()));
    // The reader ends the whole session (all other tasks) when it finishes, so they are all
    // registered before it starts (it may end at once).
    let mut rest = vec![writer.abort_handle(), ticker.abort_handle()];
    rest.extend(crypto_tasks.iter().cloned());
    let others: Arc<std::sync::Mutex<Vec<AbortHandle>>> = Arc::new(std::sync::Mutex::new(rest));
    let watch = Watch { epoch, seen, limits: limits.liveness };
    let reader = tokio::spawn(reader_task(
        rd,
        tx.clone(),
        sink,
        clip,
        width,
        height,
        stats.clone(),
        End { on_end, phase, others, watch },
    ));
    let mut tasks = vec![writer.abort_handle(), reader.abort_handle(), ticker.abort_handle()];
    tasks.extend(crypto_tasks);
    Ok(Session { tx, tasks, stats, once })
}

/// A server's hello and the version Glance answers it with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Version {
    /// What the server said (digits that don't parse read as 0).
    pub major: u32,
    pub minor: u32,
    /// The minor version Glance speaks: 3, 7 or 8.
    pub speak: u32,
    /// The 12 bytes Glance sends back: `RFB 003.00x\n`.
    pub reply: [u8; 12],
}

/// The version to answer a 12-byte hello with, or `None` when it doesn't start with `RFB `.
/// Used by the login handshake and the connection check (`probe.rs`), so both answer alike.
pub(crate) fn client_version(hello: &[u8; 12]) -> Option<Version> {
    if &hello[..4] != b"RFB " {
        return None;
    }
    let num = |s: &[u8]| std::str::from_utf8(s).ok().and_then(|s| s.parse::<u32>().ok()).unwrap_or(0);
    let (major, minor) = (num(&hello[4..7]), num(&hello[8..11]));
    // Apple advertises 3.889; we speak plain 3.8, which it accepts.
    let speak = if major > 3 || minor >= 8 { 8 } else if minor == 7 { 7 } else { 3 };
    let mut reply = *b"RFB 003.000\n";
    reply[10] = b'0' + speak as u8;
    Some(Version { major, minor, speak, reply })
}

/// Whether a hello is exactly `RFB ddd.ddd\n` (the connection check writes nothing otherwise).
pub(crate) fn is_strict_hello(hello: &[u8; 12]) -> bool {
    let digits = |r: std::ops::Range<usize>| hello[r].iter().all(u8::is_ascii_digit);
    &hello[..4] == b"RFB " && digits(4..7) && hello[7] == b'.' && digits(8..11) && hello[11] == b'\n'
}

type Handshake = (Rd<BoxR>, BoxW, Vec<AbortHandle>, Option<trust::Login>);

/// Version + security handshake. Encrypted logins replace the streams, so they're returned,
/// with the login a one-time "Connect anyway" was used for.
async fn handshake(mut rd: Rd<BoxR>, mut w: BoxW, opts: &ConnectOptions, phase: &Arc<Phase>) -> Result<Handshake> {
    let mut ver = [0u8; 12];
    rd.fill(&mut ver).await.context("The server closed the connection before saying hello")?;
    let Some(version) = client_version(&ver) else {
        return Err(fail(FailKind::Protocol, "That port isn't a VNC server"));
    };
    let minor = version.speak;
    w.write_all(&version.reply).await?;

    let endpoint = trust::endpoint(&opts.host, opts.port);
    // A server that proved its identity before must keep doing so: otherwise anything at its
    // address could offer a login without one (VNC password, Apple's, none) and get the password.
    let pinned = trust::pinned(&endpoint);
    let downgrade = |offered: &[u8]| {
        fail(
            FailKind::Downgrade,
            format!(
                "Not connected: this server proved its identity with an encrypted login before, but now offers only \
                 logins that can't (security types {offered:?}). Your password wasn't sent. If you changed the \
                 server's settings on purpose, use Forget server identity in this machine's settings."
            ),
        )
    };
    let refused = |reason: String| fail(FailKind::Refused, format!("Server refused the connection: {reason}"));

    let grant: Option<trust::LoginGrant>;
    let chosen: u8 = if minor >= 7 {
        let n = rd.u8().await? as usize;
        if n == 0 {
            return Err(refused(read_reason(&mut rd).await?));
        }
        let types = rd.bytes(n).await?;
        let allowed = |t: u8| match pinned {
            None => true,
            Some(trust::Kind::Tls) => t == secure::VENCRYPT,
            Some(trust::Kind::Rsa) => t == secure::RA2 || t == secure::RA2_256,
        };
        let types: Vec<u8> = {
            let kept: Vec<u8> = types.iter().copied().filter(|&t| allowed(t)).collect();
            if kept.is_empty() {
                return Err(downgrade(&types));
            }
            kept
        };
        let has = |t: u8| types.contains(&t);
        let pw = !opts.password.is_empty();
        // Preference: RSA-AES (encrypted, the server's key is checked), macOS login, VNC password,
        // VeNCrypt TLS, none. Encrypted first, so a server offering both is checked rather than
        // warned about; a failed RSA-AES login is never retried with a weaker one.
        let chosen = if has(secure::RA2_256) && pw {
            secure::RA2_256
        } else if has(secure::RA2) && pw {
            secure::RA2
        } else if has(30) && !opts.username.is_empty() {
            30
        } else if has(2) && pw {
            2
        } else if has(secure::VENCRYPT) && (pw || !has(1)) {
            secure::VENCRYPT
        } else if has(1) {
            1
        } else if has(30) {
            return Err(fail(FailKind::NeedsLogin, "This Mac needs your macOS username and password."));
        } else if has(2) || has(secure::RA2) || has(secure::RA2_256) {
            return Err(fail(FailKind::NeedsLogin, "This server needs a password."));
        } else {
            return Err(fail(FailKind::Protocol, format!("No supported login method (server offers security types {types:?})")));
        };
        // A login without server identity goes only with the person's say-so (checked before
        // even naming the login to the server).
        grant = weak_login_grant(chosen, &endpoint, opts)?;
        w.write_all(&[chosen]).await?;
        chosen
    } else {
        let t = match rd.u32().await? {
            0 => return Err(refused(read_reason(&mut rd).await?)),
            t @ (1 | 2) if pinned.is_none() => t as u8,
            t @ (1 | 2) => return Err(downgrade(&[t as u8])),
            t => return Err(fail(FailKind::Protocol, format!("Unsupported security type {t}"))),
        };
        grant = weak_login_grant(t, &endpoint, opts)?;
        t
    };

    let mut tasks = Vec::new();
    let not_approved = || fail(FailKind::Unverified, "Not connected: this login wasn't approved");
    let expect = secure::Expect { endpoint: &endpoint, approved: opts.trust.as_deref(), phase: phase.clone() };
    match chosen {
        1 => {}
        secure::RA2 | secure::RA2_256 => {
            let up = secure::rsa_aes(rd, w, chosen, &opts.username, &opts.password, &expect).await?;
            (rd, w, tasks) = (up.rd, up.w, up.tasks);
        }
        secure::VENCRYPT => {
            let up = secure::vencrypt(rd, w, &opts.host, &opts.username, &opts.password, &expect).await?;
            (rd, w, tasks) = (up.rd, up.w, up.tasks);
        }
        2 => {
            // Fails closed: never sent without the person's say-so (see weak_login_grant).
            if !grant.as_ref().is_some_and(|g| g.login() == trust::Login::Vnc) {
                return Err(not_approved());
            }
            let mut challenge = [0u8; 16];
            rd.fill(&mut challenge).await?;
            phase.mark_sent();
            w.write_all(&auth::vnc_response(&opts.password, &challenge)).await?;
        }
        30 => {
            if !grant.as_ref().is_some_and(|g| g.login() == trust::Login::Ard) {
                return Err(not_approved());
            }
            let generator = rd.u16().await?;
            let key_len = rd.u16().await? as usize;
            if !(16..=1024).contains(&key_len) {
                return Err(fail(FailKind::Protocol, format!("Unexpected ARD key length {key_len}")));
            }
            let prime = rd.bytes(key_len).await?;
            let server_pub = rd.bytes(key_len).await?;
            let reply = auth::ard_response(generator, &prime, &server_pub, &opts.username, &opts.password);
            let mut msg = reply.ciphertext.to_vec();
            msg.extend(reply.client_pub);
            phase.mark_sent();
            w.write_all(&msg).await?;
        }
        _ => unreachable!(),
    }
    w.flush().await?;

    if chosen != 1 || minor >= 8 {
        let login_failed = |m: String| fail(FailKind::LoginFailed, m);
        let result = rd.u32().await.map_err(|_| login_failed("Login failed. Check your username and password.".into()))?;
        if result != 0 {
            let reason = if minor >= 8 { read_reason(&mut rd).await.unwrap_or_default() } else { String::new() };
            if reason.is_empty() {
                return Err(login_failed("Login failed. Check your username and password.".into()));
            }
            return Err(login_failed(format!("Login failed: {reason}")));
        }
    }
    phase.mark_accepted();
    let once = grant.filter(|g| g.once()).map(|g| g.login());
    Ok((rd, w, tasks, once))
}

/// For a login without server identity (Apple's, VNC password): the person's permission to send
/// it, or the question for them. Other logins need none.
fn weak_login_grant(chosen: u8, endpoint: &str, opts: &ConnectOptions) -> Result<Option<trust::LoginGrant>> {
    let login = match chosen {
        30 => trust::Login::Ard,
        2 => trust::Login::Vnc,
        _ => return Ok(None),
    };
    trust::check_login(endpoint, login, opts.unverified.as_ref(), opts.tailnet, opts.resume).map(Some)
}

/// A reason the server gives in its own words. It's shown to the person, so it must never be
/// able to pass for Glance's own trust prompt.
async fn read_reason<R: AsyncRead + Unpin>(rd: &mut Rd<R>) -> Result<String> {
    let n = rd.u32().await? as usize;
    let text = String::from_utf8_lossy(&rd.bytes(n.min(64 * 1024)).await?).into_owned();
    Ok(text.replace(trust::MARKER.trim_end(), "[removed]").replace(trust::LOGIN_MARKER.trim_end(), "[removed]"))
}

fn set_pixel_format() -> Vec<u8> {
    // 32bpp, depth 24, little-endian, true colour, R/G/B max 255 at shifts 0/8/16 â†’ bytes R G B X.
    vec![0, 0, 0, 0, 32, 24, 0, 1, 0, 255, 0, 255, 0, 255, 0, 8, 16, 0, 0, 0]
}

fn set_encodings(q: Quality) -> Vec<u8> {
    const RAW: i32 = 0;
    const COPYRECT: i32 = 1;
    const HEXTILE: i32 = 5;
    const TIGHT: i32 = 7;
    const ZRLE: i32 = 16;
    const CURSOR: i32 = -239;
    const DESKTOP_SIZE: i32 = -223;
    const LAST_RECT: i32 = -224;
    const EXTENDED_DESKTOP_SIZE: i32 = -308; // screen layout, for picking one monitor
    let quality = |level: i32| -32 + level;
    let compress = |level: i32| -256 + level;

    let mut e = match q {
        Quality::Sharp => vec![ZRLE, TIGHT, HEXTILE, COPYRECT, RAW],
        _ => vec![TIGHT, ZRLE, HEXTILE, COPYRECT, RAW],
    };
    e.extend([CURSOR, EXTENDED_DESKTOP_SIZE, DESKTOP_SIZE, LAST_RECT]);
    match q {
        Quality::Sharp => e.push(compress(1)), // no JPEG quality level â†’ Tight stays lossless
        Quality::Balanced => e.extend([quality(8), compress(2)]),
        Quality::Smooth => e.extend([quality(5), compress(6)]),
    }

    let mut out = vec![2, 0];
    out.extend((e.len() as u16).to_be_bytes());
    for v in e {
        out.extend(v.to_be_bytes());
    }
    out
}

fn fb_request(buf: &mut Vec<u8>, incremental: bool, w: u16, h: u16) {
    buf.extend([3, incremental as u8, 0, 0, 0, 0]);
    buf.extend(w.to_be_bytes());
    buf.extend(h.to_be_bytes());
}

fn encode(m: &Out, buf: &mut Vec<u8>) {
    match m {
        Out::Pointer { mask, x, y } => {
            buf.extend([5, *mask]);
            buf.extend(x.to_be_bytes());
            buf.extend(y.to_be_bytes());
        }
        Out::Key { down, keysym } => {
            buf.extend([4, *down as u8, 0, 0]);
            buf.extend(keysym.to_be_bytes());
        }
        Out::CutText(s) => {
            // RFB clipboard is Latin-1.
            let bytes: Vec<u8> = s.chars().map(|c| if (c as u32) < 256 { c as u8 } else { b'?' }).collect();
            buf.extend([6, 0, 0, 0]);
            buf.extend((bytes.len() as u32).to_be_bytes());
            buf.extend(bytes);
        }
        Out::Request { incremental, w, h } => fb_request(buf, *incremental, *w, *h),
    }
}

async fn writer_loop<W: AsyncWrite + Unpin>(mut w: W, mut rx: mpsc::UnboundedReceiver<Out>) -> Result<()> {
    let mut buf = Vec::with_capacity(256);
    while let Some(m) = rx.recv().await {
        buf.clear();
        encode(&m, &mut buf);
        while let Ok(m) = rx.try_recv() {
            encode(&m, &mut buf);
        }
        w.write_all(&buf).await?;
        w.flush().await?;
    }
    Ok(())
}

async fn stats_loop(stats: Arc<Stats>, sink: Sink) {
    let mut tick = tokio::time::interval(Duration::from_secs(1));
    let mut last = Instant::now();
    let mut last_bytes = 0u64;
    loop {
        tick.tick().await;
        if stats.closed.load(Ordering::Relaxed) {
            return;
        }
        let secs = last.elapsed().as_secs_f64().max(0.001);
        last = Instant::now();
        let bytes = stats.bytes.load(Ordering::Relaxed);
        let frames = stats.frames.swap(0, Ordering::Relaxed);
        let kbps = ((bytes - last_bytes) as f64 * 8.0 / 1000.0 / secs) as u32;
        last_bytes = bytes;
        sink(stats_event((frames as f64 / secs).round() as u32, kbps));
    }
}

/// What the watchdog needs: when the session started and when a byte last arrived (ms).
struct Watch {
    epoch: Instant,
    seen: Arc<AtomicU64>,
    limits: Liveness,
}

/// How a session ends: who to tell, and the session's other tasks to stop.
struct End {
    on_end: OnEnd,
    phase: Arc<Phase>,
    others: Arc<std::sync::Mutex<Vec<AbortHandle>>>,
    watch: Watch,
}

/// The kind and the words for the end of a live session. Kinds come from where the failure
/// happened, never from the text.
fn end_kind(res: &Result<()>, phase: &Phase) -> (FailKind, String) {
    if phase.tampered() {
        return (FailKind::Tampered, "The encrypted connection was tampered with or got out of step.".into());
    }
    // The session was established (the login, if any, was accepted), so any failure of the
    // socket from here on is a lost connection, whatever kind the OS gave it.
    let dropped = || (FailKind::Dropped, "The machine closed the connection.".to_string());
    if phase.lost() {
        return dropped();
    }
    match res {
        Ok(()) => (FailKind::Closed, "The connection was closed.".into()),
        Err(e) => match kind_of(e) {
            FailKind::Dropped => dropped(),
            FailKind::Other if transport_failed(e) => dropped(),
            k => (k, format!("{e:#}")),
        },
    }
}

/// Ends when a byte hasn't arrived for `silent`; after `probe` without one, asks the server for
/// a 1×1 update (at most one outstanding), which any working server answers.
async fn watchdog(watch: &Watch, tx: &mpsc::UnboundedSender<Out>) {
    let ms = |d: Duration| d.as_millis() as u64;
    let mut probe_at: Option<u64> = None;
    loop {
        tokio::time::sleep(watch.limits.tick).await;
        let now = ms(watch.epoch.elapsed());
        let last = watch.seen.load(Ordering::SeqCst);
        if probe_at.is_some_and(|p| last >= p) {
            probe_at = None; // answered (or anything else arrived; ms resolution, so ">=")
        }
        let idle = now.saturating_sub(last);
        if idle >= ms(watch.limits.silent) {
            return;
        }
        if idle >= ms(watch.limits.probe) && probe_at.is_none() {
            probe_at = Some(now);
            let _ = tx.send(Out::Request { incremental: false, w: 1, h: 1 });
        }
    }
}

#[allow(clippy::too_many_arguments)]
async fn reader_task<R: AsyncRead + Unpin>(
    rd: Rd<R>,
    tx: mpsc::UnboundedSender<Out>,
    sink: Sink,
    clip: ClipSink,
    w: u16,
    h: u16,
    stats: Arc<Stats>,
    end: End,
) {
    let res = tokio::select! {
        r = read_loop(rd, &tx, &sink, &clip, w, h, &stats) => r,
        _ = watchdog(&end.watch, &tx) => Err(fail(FailKind::Silent, "The machine stopped responding.")),
    };
    let (kind, reason) = end_kind(&res, &end.phase);
    // Everything else of this session stops now (writer, stats, crypto): the socket closes.
    for t in end.others.lock().unwrap().drain(..) {
        t.abort();
    }
    stats.closed.store(true, Ordering::SeqCst);
    (end.on_end)(kind);
    sink(closed_event(kind, &reason));
}

async fn read_loop<R: AsyncRead + Unpin>(
    mut rd: Rd<R>,
    tx: &mpsc::UnboundedSender<Out>,
    sink: &Sink,
    clip: &ClipSink,
    mut w: u16,
    mut h: u16,
    stats: &Stats,
) -> Result<()> {
    let mut dec = Decoders::new();
    loop {
        let msg_type = match rd.u8().await {
            Ok(t) => t,
            Err(e) if e.kind() == std::io::ErrorKind::UnexpectedEof => return Ok(()),
            Err(e) => return Err(e.into()),
        };
        match msg_type {
            0 => {
                rd.skip(1).await?;
                let n = rd.u16().await?;
                let mut batch = Batch::new();
                let mut resized = false;
                for _ in 0..n {
                    let x = rd.u16().await?;
                    let y = rd.u16().await?;
                    let rw = rd.u16().await?;
                    let rh = rd.u16().await?;
                    let enc = rd.i32().await?;
                    if enc == -224 {
                        break; // LastRect
                    }
                    decode_rect(&mut rd, &mut dec, &mut batch, x, y, rw, rh, enc).await?;
                    // ExtendedDesktopSize: y is the status; non-zero means "your request failed".
                    if enc == -223 || (enc == -308 && y == 0) {
                        resized = resized || (rw, rh) != (w, h);
                        (w, h) = (rw, rh);
                    }
                }
                if !batch.is_empty() {
                    sink(batch.finish());
                }
                stats.frames.fetch_add(1, Ordering::Relaxed);
                let _ = tx.send(Out::Request { incremental: !resized, w, h });
            }
            1 => {
                // SetColourMapEntries: irrelevant in true-colour mode.
                rd.skip(1).await?;
                let _first = rd.u16().await?;
                let n = rd.u16().await? as usize;
                rd.skip(n * 6).await?;
            }
            2 => sink(vec![EV_BELL]),
            3 => {
                rd.skip(3).await?;
                let len = rd.u32().await? as usize;
                let data = rd.bytes(len.min(16 << 20)).await?;
                if len > data.len() {
                    rd.skip(len - data.len()).await?;
                }
                clip(data.iter().map(|&b| b as char).collect());
            }
            other => return Err(fail(FailKind::Protocol, format!("Unexpected message type {other} from server"))),
        }
        stats.bytes.store(rd.total, Ordering::Relaxed);
    }
}

#[allow(clippy::too_many_arguments)]
async fn decode_rect<R: AsyncRead + Unpin>(
    rd: &mut Rd<R>,
    dec: &mut Decoders,
    batch: &mut Batch,
    x: u16,
    y: u16,
    w: u16,
    h: u16,
    enc: i32,
) -> Result<()> {
    let (uw, uh) = (w as usize, h as usize);
    match enc {
        0 => {
            let mut px = rd.bytes(uw * uh * 4).await?;
            for p in px.chunks_exact_mut(4) {
                p[3] = 255;
            }
            batch.pixels(x, y, w, h, &px);
        }
        1 => {
            let sx = rd.u16().await?;
            let sy = rd.u16().await?;
            batch.copy(x, y, w, h, sx, sy);
        }
        5 => {
            let img = hextile(rd, uw, uh).await?;
            batch.pixels(x, y, w, h, &img);
        }
        7 => tight(rd, dec, batch, x, y, w, h).await?,
        16 => {
            let len = rd.u32().await? as usize;
            let data = rd.bytes(len).await?;
            let img = decode::zrle(&mut dec.zrle, &mut dec.zrle_out, &data, uw, uh)?;
            batch.pixels(x, y, w, h, &img);
        }
        -223 => batch.resize(w, h),
        -308 => {
            let n = rd.u8().await? as usize;
            rd.skip(3).await?;
            let mut screens = Vec::with_capacity(n);
            for _ in 0..n {
                let _id = rd.u32().await?;
                let sx = rd.u16().await?;
                let sy = rd.u16().await?;
                let sw = rd.u16().await?;
                let sh = rd.u16().await?;
                let _flags = rd.u32().await?;
                screens.push([sx, sy, sw, sh]);
            }
            if y == 0 {
                batch.resize(w, h);
                batch.screens(&screens);
            }
        }
        -239 => {
            let px = rd.bytes(uw * uh * 4).await?;
            let row = (uw + 7) / 8;
            let mask = rd.bytes(row * uh).await?;
            let mut rgba = px;
            for yy in 0..uh {
                for xx in 0..uw {
                    let bit = mask[yy * row + xx / 8] >> (7 - (xx % 8)) & 1;
                    rgba[(yy * uw + xx) * 4 + 3] = if bit == 1 { 255 } else { 0 };
                }
            }
            batch.cursor(x, y, w, h, &rgba);
        }
        other => return Err(fail(FailKind::Protocol, format!("Server used an encoding we didn't ask for ({other})"))),
    }
    Ok(())
}

async fn hextile<R: AsyncRead + Unpin>(rd: &mut Rd<R>, w: usize, h: usize) -> Result<Vec<u8>> {
    let mut img = vec![0u8; w * h * 4];
    let (mut bg, mut fg) = ([0, 0, 0, 255], [0, 0, 0, 255]);
    let fill = |img: &mut [u8], x0: usize, y0: usize, fw: usize, fh: usize, px: [u8; 4]| {
        for yy in y0..(y0 + fh).min(h) {
            for xx in x0..(x0 + fw).min(w) {
                let o = (yy * w + xx) * 4;
                img[o..o + 4].copy_from_slice(&px);
            }
        }
    };
    for ty in (0..h).step_by(16) {
        for tx in (0..w).step_by(16) {
            let (tw, th) = ((w - tx).min(16), (h - ty).min(16));
            let mask = rd.u8().await?;
            if mask & 1 != 0 {
                let mut raw = rd.bytes(tw * th * 4).await?;
                for (i, p) in raw.chunks_exact_mut(4).enumerate() {
                    p[3] = 255;
                    let o = ((ty + i / tw) * w + tx + i % tw) * 4;
                    img[o..o + 4].copy_from_slice(p);
                }
                continue;
            }
            if mask & 2 != 0 {
                bg = rd.pixel().await?;
            }
            if mask & 4 != 0 {
                fg = rd.pixel().await?;
            }
            fill(&mut img, tx, ty, tw, th, bg);
            if mask & 8 != 0 {
                let n = rd.u8().await?;
                for _ in 0..n {
                    let c = if mask & 16 != 0 { rd.pixel().await? } else { fg };
                    let xy = rd.u8().await? as usize;
                    let wh = rd.u8().await? as usize;
                    fill(&mut img, tx + (xy >> 4), ty + (xy & 15), (wh >> 4) + 1, (wh & 15) + 1, c);
                }
            }
        }
    }
    Ok(img)
}

#[allow(clippy::too_many_arguments)]
pub(crate) async fn tight<R: AsyncRead + Unpin>(
    rd: &mut Rd<R>,
    dec: &mut Decoders,
    batch: &mut Batch,
    x: u16,
    y: u16,
    w: u16,
    h: u16,
) -> Result<()> {
    let (uw, uh) = (w as usize, h as usize);
    let ctl = rd.u8().await?;
    for i in 0..4 {
        if ctl & (1 << i) != 0 {
            dec.tight[i] = flate2::Decompress::new(true);
        }
    }
    let comp = ctl >> 4;
    if comp == 8 {
        let mut p = [0u8; 3];
        rd.fill(&mut p).await?;
        batch.fill(x, y, w, h, [p[0], p[1], p[2], 255]);
        return Ok(());
    }
    if comp == 9 {
        let len = rd.compact_len().await?;
        let data = rd.bytes(len).await?;
        batch.pixels(x, y, w, h, &decode::jpeg(&data, uw, uh)?);
        return Ok(());
    }
    if comp > 9 {
        bail!("Invalid Tight compression type {comp}");
    }
    let stream = (comp & 3) as usize;
    let filter = if comp & 4 != 0 { rd.u8().await? } else { 0 };

    let img = match filter {
        0 => decode::rgb_to_rgba(&tight_data(rd, dec, stream, uw * uh * 3).await?),
        1 => {
            let n = rd.u8().await? as usize + 1;
            let raw = rd.bytes(n * 3).await?;
            let pal: Vec<[u8; 4]> = raw.chunks_exact(3).map(|p| [p[0], p[1], p[2], 255]).collect();
            let size = if n == 2 { (uw + 7) / 8 * uh } else { uw * uh };
            decode::tight_palette(&pal, &tight_data(rd, dec, stream, size).await?, uw, uh)?
        }
        2 => decode::tight_gradient(&tight_data(rd, dec, stream, uw * uh * 3).await?, uw, uh)?,
        f => bail!("Invalid Tight filter {f}"),
    };
    batch.pixels(x, y, w, h, &img);
    Ok(())
}

async fn tight_data<R: AsyncRead + Unpin>(rd: &mut Rd<R>, dec: &mut Decoders, stream: usize, size: usize) -> Result<Vec<u8>> {
    if size < 12 {
        return Ok(rd.bytes(size).await?);
    }
    let len = rd.compact_len().await?;
    let compressed = rd.bytes(len).await?;
    let mut out = Vec::with_capacity(size);
    decode::inflate(&mut dec.tight[stream], &compressed, &mut out)?;
    if out.len() < size {
        bail!("Tight data truncated ({} of {size} bytes)", out.len());
    }
    out.truncate(size);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use aes::cipher::{generic_array::GenericArray, BlockDecrypt, KeyInit};
    use md5::{Digest, Md5};
    use num_bigint::BigUint;
    use std::sync::Mutex;
    use tokio::io::AsyncReadExt;

    /// Runs the handshake against a fake server that sends `hello`, then records everything
    /// the client sends until it hangs up. Returns the client's error and what it sent.
    async fn handshake_against(ep_host: &str, hello: Vec<u8>) -> (String, Vec<u8>) {
        let (res, sent) = handshake_with(opts_for(ep_host), hello).await;
        (res.expect_err("the handshake should have been refused"), sent)
    }

    fn opts_for(host: &str) -> ConnectOptions {
        ConnectOptions {
            host: host.into(),
            port: 5900,
            username: "alice".into(),
            password: "s3cret".into(),
            quality: Quality::Balanced,
            trust: None,
            unverified: None,
            automatic: false,
            tailnet: false,
            resume: None,
        }
    }

    /// Like `handshake_against`, with any options. The fake server never answers a login, so a
    /// handshake that goes ahead is cut off after a moment: what matters is what the client sent.
    async fn handshake_with(opts: ConnectOptions, hello: Vec<u8>) -> (Result<(), String>, Vec<u8>) {
        let (client, server) = tokio::io::duplex(1 << 16);
        let (cr, cw) = tokio::io::split(client);
        let (mut sr, mut sw) = tokio::io::split(server);
        let server_task = tokio::spawn(async move {
            sw.write_all(&hello).await.unwrap();
            let mut got = Vec::new();
            let _ = tokio::time::timeout(Duration::from_secs(5), sr.read_to_end(&mut got)).await;
            (got, sw)
        });
        let sink: Sink = Arc::new(|_| {});
        let clip: ClipSink = Arc::new(|_| {});
        let res = match tokio::time::timeout(Duration::from_millis(500), start_on(Box::new(cr), Box::new(cw), opts, sink, clip)).await {
            Ok(Ok(_)) => Ok(()),
            Ok(Err(e)) => Err(format!("{e:#}")),
            Err(_) => Ok(()), // went ahead and is waiting for the server's answer
        };
        let (got, _sw) = server_task.await.unwrap();
        (res, got)
    }

    fn hello(version: &[u8], types: &[u8]) -> Vec<u8> {
        let mut h = version.to_vec();
        h.push(types.len() as u8);
        h.extend(types);
        h
    }

    fn unverified_json(err: &str) -> serde_json::Value {
        assert!(err.starts_with(trust::LOGIN_MARKER), "{err}");
        serde_json::from_str(&err[trust::LOGIN_MARKER.len()..]).unwrap()
    }

    /// Before a login without server identity (Apple's, VNC password) to a server that never
    /// proved one, nothing goes past the version: not even the choice of login.
    #[tokio::test]
    async fn unverified_login_sends_nothing() {
        let v38 = b"RFB 003.008\n";
        // (host, what the server sends, username, the login asked about, the version we answer)
        type Case<'a> = (&'a str, Vec<u8>, &'a str, &'a str, &'a [u8]);
        let cases: [Case; 5] = [
            ("uv-ard", hello(b"RFB 003.889\n", &[30]), "alice", "ard", v38),
            ("uv-vnc", hello(v38, &[2]), "alice", "vnc", v38),
            ("uv-vnc-nouser", hello(v38, &[30, 2]), "", "vnc", v38),
            ("uv-33", [b"RFB 003.003\n".as_slice(), &2u32.to_be_bytes()].concat(), "alice", "vnc", b"RFB 003.003\n"),
            ("uv-35", [b"RFB 003.005\n".as_slice(), &2u32.to_be_bytes()].concat(), "alice", "vnc", b"RFB 003.003\n"),
        ];
        for (host, hello, user, login, version) in cases {
            let mut opts = opts_for(host);
            opts.username = user.into();
            let (res, sent) = handshake_with(opts, hello).await;
            let err = res.expect_err(host);
            let json = unverified_json(&err);
            assert_eq!(json["login"], login, "{host}");
            assert_eq!(json["endpoint"], format!("{host}:5900"));
            assert_eq!(json["can_remember"], false, "not a Tailscale address");
            assert!(!err.contains("s3cret") && !err.contains("alice"), "{err}");
            assert_eq!(sent, version, "{host}: nothing after the version");
        }
    }

    /// "Connect anyway" counts once, only for the login Glance offered at that endpoint.
    #[tokio::test]
    async fn connect_anyway_sends_only_for_offered_kind() {
        let v = b"RFB 003.008\n";
        let ard = || Some(trust::Proceed { login: trust::Login::Ard, remember: false });
        let try_with = |p: Option<trust::Proceed>, types: &'static [u8]| {
            let mut opts = opts_for("anyway");
            opts.unverified = p;
            let mut h = hello(v, types);
            if types.len() == 1 && types[0] == 30 {
                // Apple's login parameters, so the client can answer if it goes ahead.
                h.extend(2u16.to_be_bytes());
                h.extend(16u16.to_be_bytes());
                h.extend([0xFFu8; 16]);
                h.extend([0x02u8; 16]);
            }
            handshake_with(opts, h)
        };
        // An answer nobody asked for counts for nothing.
        let (res, sent) = try_with(ard(), &[30]).await;
        assert!(res.is_err() && sent == v);
        // Now Apple's login has been offered; the server switches to a VNC password: asks again.
        let (res, sent) = try_with(ard(), &[2]).await;
        assert_eq!(unverified_json(&res.unwrap_err())["login"], "vnc");
        assert_eq!(sent, v);
        // And back to Apple's: the offer is now the VNC one, so asks again.
        let (res, _) = try_with(ard(), &[30]).await;
        assert_eq!(unverified_json(&res.unwrap_err())["login"], "ard");
        // Answering what was offered: Apple's login goes (its type, then the 144-byte reply).
        let (res, sent) = try_with(ard(), &[30]).await;
        assert!(res.is_ok());
        assert_eq!(&sent[..12], v);
        assert_eq!(sent[12], 30);
        assert_eq!(sent.len(), 12 + 1 + 128 + 16);
        // Once: the same answer again doesn't send anything.
        let (res, sent) = try_with(ard(), &[30]).await;
        assert!(res.is_err() && sent == v);
    }

    /// A server offering both RSA-AES and Apple's login gets the encrypted one (its key is
    /// checked instead of a warning), and Apple's is never sent in the same attempt.
    #[tokio::test]
    async fn encrypted_login_preferred_over_ard() {
        for (host, types, want) in [("pref-129", [30u8, secure::RA2_256], secure::RA2_256), ("pref-5", [30, secure::RA2], secure::RA2)] {
            let (_, sent) = handshake_with(opts_for(host), hello(b"RFB 003.008\n", &types)).await;
            assert_eq!(sent.get(12), Some(&want), "{host}");
            assert!(!sent[13..].contains(&30), "{host}: no Apple login");
        }
    }

    #[tokio::test]
    async fn none_login_never_warns() {
        let mut opts = opts_for("none-login");
        opts.password = String::new();
        opts.username = String::new();
        let (res, sent) = handshake_with(opts, hello(b"RFB 003.008\n", &[1])).await;
        assert!(res.as_ref().err().is_none_or(|e| !e.starts_with(trust::LOGIN_MARKER)), "{res:?}");
        assert_eq!(sent.get(12), Some(&1));
    }

    /// A server that proved its identity before can't get the password by offering only logins
    /// without one: the client refuses after the version, before choosing anything.
    #[tokio::test]
    async fn pinned_server_refuses_downgrade() {
        for (host, kind) in [("pinned-tls", trust::Kind::Tls), ("pinned-rsa", trust::Kind::Rsa)] {
            trust::pin_for_test(&trust::endpoint(host, 5900), kind, "AA:BB");
            for types in [vec![30u8], vec![2], vec![1], vec![30, 2, 1]] {
                let mut hello = b"RFB 003.889\n".to_vec();
                hello.push(types.len() as u8);
                hello.extend(&types);
                let (err, sent) = handshake_against(host, hello).await;
                assert!(err.contains("Your password wasn't sent"), "{host} {types:?}: {err}");
                assert_eq!(sent, b"RFB 003.008\n", "{host} {types:?}: nothing after the version");
            }
            // RFB 3.3 servers pick the type themselves.
            let mut hello = b"RFB 003.003\n".to_vec();
            hello.extend(2u32.to_be_bytes());
            let (err, sent) = handshake_against(host, hello).await;
            assert!(err.contains("Your password wasn't sent"), "{host} 3.3: {err}");
            assert_eq!(sent, b"RFB 003.003\n");
        }
    }

    /// Text a server sends can't pass for Glance's own trust prompt.
    #[tokio::test]
    async fn server_reasons_cannot_carry_the_trust_marker() {
        let reason = format!("{}{{\"endpoint\":\"x:1\",\"kind\":\"tls\",\"fingerprint\":\"AA\",\"previous\":null}}", trust::MARKER);
        let mut hello = b"RFB 003.008\n".to_vec();
        hello.push(0);
        hello.extend((reason.len() as u32).to_be_bytes());
        hello.extend(reason.as_bytes());
        let (err, _) = handshake_against("reason-test", hello).await;
        assert!(err.starts_with("Server refused the connection"), "{err}");
        assert!(!err.contains(trust::MARKER.trim_end()), "{err}");

        let reason = format!("{}{{\"endpoint\":\"x:1\",\"login\":\"ard\",\"can_remember\":true}}", trust::LOGIN_MARKER);
        let mut hello = b"RFB 003.008\n".to_vec();
        hello.push(0);
        hello.extend((reason.len() as u32).to_be_bytes());
        hello.extend(reason.as_bytes());
        let (err, _) = handshake_against("reason-test-2", hello).await;
        assert!(err.starts_with("Server refused the connection"), "{err}");
        assert!(!err.contains(trust::LOGIN_MARKER.trim_end()), "{err}");

        // A failed login's reason (3.8), and the marker split around a scrubbed one.
        let reason = format!("{}{{}} UNVERIFIED_UNVERIFIED_LOGIN LOGIN", trust::LOGIN_MARKER);
        let mut h = super::tests::hello(b"RFB 003.008\n", &[1]);
        h.extend(1u32.to_be_bytes());
        h.extend((reason.len() as u32).to_be_bytes());
        h.extend(reason.as_bytes());
        let mut opts = opts_for("reason-test-3");
        opts.password = String::new();
        let (res, _) = handshake_with(opts, h).await;
        let err = res.unwrap_err();
        assert!(err.starts_with("Login failed: "), "{err}");
        assert!(!err.contains(trust::LOGIN_MARKER.trim_end()), "{err}");
    }

    /// End-to-end: a fake macOS-style server (RFB 3.889, ARD auth) sends one update with a
    /// raw rect, a copy rect and a hextile rect; we check the UI events that come out.
    #[tokio::test]
    async fn session_against_fake_ard_server() {
        let (client, server) = tokio::io::duplex(1 << 20);
        let (cr, cw) = tokio::io::split(client);
        let (mut sr, mut sw) = tokio::io::split(server);

        let events: Arc<Mutex<Vec<Vec<u8>>>> = Arc::default();
        let ev = events.clone();
        let sink: Sink = Arc::new(move |b| ev.lock().unwrap().push(b));
        let clip: ClipSink = Arc::new(|_| {});

        let server_task = tokio::spawn(async move {
            let p = (BigUint::from(1u8) << 127u32) - 1u8;
            let pb = p.to_bytes_be();
            let server_priv = BigUint::from(987654321u64);
            let spub = BigUint::from(2u8).modpow(&server_priv, &p).to_bytes_be();
            let mut spub_padded = vec![0u8; 16 - spub.len()];
            spub_padded.extend(&spub);

            sw.write_all(b"RFB 003.889\n").await.unwrap();
            let mut ver = [0u8; 12];
            sr.read_exact(&mut ver).await.unwrap();
            assert_eq!(&ver, b"RFB 003.008\n");
            sw.write_all(&[2, 2, 30]).await.unwrap();
            assert_eq!(sr.read_u8().await.unwrap(), 30);

            sw.write_all(&2u16.to_be_bytes()).await.unwrap();
            sw.write_all(&16u16.to_be_bytes()).await.unwrap();
            sw.write_all(&pb).await.unwrap();
            sw.write_all(&spub_padded).await.unwrap();

            let mut reply = [0u8; 128 + 16];
            sr.read_exact(&mut reply).await.unwrap();
            let shared = BigUint::from_bytes_be(&reply[128..]).modpow(&server_priv, &p).to_bytes_be();
            let mut sp = vec![0u8; 16 - shared.len()];
            sp.extend(shared);
            let aes = aes::Aes128::new(GenericArray::from_slice(&Md5::digest(&sp)));
            let mut creds = reply[..128].to_vec();
            for c in creds.chunks_mut(16) {
                aes.decrypt_block(GenericArray::from_mut_slice(c));
            }
            assert_eq!(&creds[..6], b"alice\0");
            assert_eq!(&creds[64..71], b"s3cret\0");
            sw.write_all(&0u32.to_be_bytes()).await.unwrap();

            assert_eq!(sr.read_u8().await.unwrap(), 1); // ClientInit shared
            let mut init = vec![0, 64, 0, 32]; // 64Ã—32
            init.extend([0u8; 16]);
            init.extend(4u32.to_be_bytes());
            init.extend(b"Mac!");
            sw.write_all(&init).await.unwrap();

            let mut spf = [0u8; 20];
            sr.read_exact(&mut spf).await.unwrap();
            assert_eq!(spf[0], 0);
            let mut se = [0u8; 4];
            sr.read_exact(&mut se).await.unwrap();
            assert_eq!(se[0], 2);
            let n = u16::from_be_bytes([se[2], se[3]]) as usize;
            let mut encs = vec![0u8; n * 4];
            sr.read_exact(&mut encs).await.unwrap();
            let mut req = [0u8; 10];
            sr.read_exact(&mut req).await.unwrap();
            assert_eq!(req, [3, 0, 0, 0, 0, 0, 0, 64, 0, 32]);

            // FramebufferUpdate with 3 rects.
            let mut u = vec![0, 0, 0, 3];
            // raw 2Ã—1 at (0,0): red, green
            u.extend([0, 0, 0, 0, 0, 2, 0, 1]);
            u.extend(0i32.to_be_bytes());
            u.extend([255, 0, 0, 0, 0, 255, 0, 0]);
            // copyrect 2Ã—1 at (10,10) from (0,0)
            u.extend([0, 10, 0, 10, 0, 2, 0, 1]);
            u.extend(1i32.to_be_bytes());
            u.extend([0, 0, 0, 0]);
            // hextile 4Ã—4 at (20,0): bg blue + one fg-white 1Ã—1 subrect at (1,2)
            u.extend([0, 20, 0, 0, 0, 4, 0, 4]);
            u.extend(5i32.to_be_bytes());
            u.extend([2 | 4 | 8, 0, 0, 255, 0, 255, 255, 255, 0, 1, 0x12, 0x00]);
            sw.write_all(&u).await.unwrap();

            // Client should immediately ask for the next incremental update.
            let mut req = [0u8; 10];
            sr.read_exact(&mut req).await.unwrap();
            assert_eq!(req[..2], [3, 1]);
            (sr, sw)
        });

        // Apple's login has no server identity: this test's warning is answered up front.
        // (A remembered choice holds only for a Tailscale peer.)
        trust::ack_for_test("fake:5900", trust::Login::Ard);
        let mut opts = opts_for("fake");
        opts.tailnet = true;
        let session = start_on(Box::new(cr), Box::new(cw), opts, sink, clip).await.expect("handshake");
        let _keep = tokio::time::timeout(Duration::from_secs(5), server_task).await.unwrap().unwrap();

        let evs = events.lock().unwrap().clone();
        drop(session);
        assert_eq!(evs[0][0], EV_INIT);
        assert_eq!(&evs[0][1..5], &[64, 0, 32, 0]);
        assert_eq!(&evs[0][5..], b"Mac!");

        let b = evs.iter().find(|e| e[0] == EV_BATCH).expect("batch event");
        assert_eq!(u32::from_le_bytes(b[1..5].try_into().unwrap()), 3);
        // record 1: pixels 2Ã—1 â†’ red, green (alpha forced to 255)
        assert_eq!(b[5], K_PIXELS);
        assert_eq!(&b[14..22], &[255, 0, 0, 255, 0, 255, 0, 255]);
        // record 2: copy
        assert_eq!(b[22], K_COPY);
        // record 3: hextile pixels 4Ã—4, pixel (1,2) white, others blue
        let r3 = 22 + 9 + 4;
        assert_eq!(b[r3], K_PIXELS);
        let px = &b[r3 + 9..r3 + 9 + 64];
        assert_eq!(&px[(2 * 4 + 1) * 4..(2 * 4 + 1) * 4 + 4], &[255, 255, 255, 255]);
        assert_eq!(&px[0..4], &[0, 0, 255, 255]);
    }

    // ───────── WI-003: failure kinds, login phase, Tailscale check, watchdog ─────────

    type SrvR = tokio::io::ReadHalf<tokio::io::DuplexStream>;
    type SrvW = tokio::io::WriteHalf<tokio::io::DuplexStream>;

    fn quick(handshake_ms: u64) -> Limits {
        Limits { handshake: Duration::from_millis(handshake_ms), liveness: Liveness::default() }
    }

    /// Runs `start_on_with` against a fake server; returns the client's result (as kind and
    /// message), whether the password was sent, and what the server read.
    async fn attempt<F, Fut>(opts: ConnectOptions, limits: Limits, server: F) -> (Result<Session, (FailKind, String)>, Arc<Phase>, Vec<u8>)
    where
        F: FnOnce(SrvR, SrvW) -> Fut + Send + 'static,
        Fut: std::future::Future<Output = (SrvR, SrvW)> + Send,
    {
        let (client, srv) = tokio::io::duplex(1 << 16);
        let (cr, cw) = tokio::io::split(client);
        let (sr, sw) = tokio::io::split(srv);
        let (rec_tx, rec_rx) = tokio::sync::oneshot::channel();
        tokio::spawn(async move {
            let (mut sr, mut sw) = server(sr, sw).await;
            let _ = sw.shutdown().await; // the server hangs up (dropping a split half alone wouldn't)
            // Record anything else the client sends until it hangs up.
            let mut got = Vec::new();
            let _ = tokio::time::timeout(Duration::from_secs(2), sr.read_to_end(&mut got)).await;
            drop(sw);
            let _ = rec_tx.send(got);
        });
        let phase: Arc<Phase> = Arc::default();
        let res = start_on_with(Box::new(cr), Box::new(cw), opts, Arc::new(|_| {}), Arc::new(|_| {}), Arc::new(|_| {}), phase.clone(), limits)
            .await
            .map_err(|e| (kind_of(&e), format!("{e:#}")));
        let tail = match &res {
            Ok(_) => Vec::new(),
            Err(_) => rec_rx.await.unwrap_or_default(),
        };
        (res, phase, tail)
    }

    /// Apple's login parameters (so the client can answer).
    fn ard_params() -> Vec<u8> {
        let mut h = 2u16.to_be_bytes().to_vec();
        h.extend(16u16.to_be_bytes());
        h.extend([0xFFu8; 16]);
        h.extend([0x02u8; 16]);
        h
    }

    #[test]
    fn retryable_kinds() {
        use FailKind::*;
        for k in [Unreachable, Dropped, Closed, LoginTimeout, Silent] {
            assert!(k.retryable(), "{k:?}");
        }
        for k in [Other, LoginFailed, Untrusted, Unverified, Downgrade, Refused, Tampered, NeedsLogin, Protocol, Cancelled, NotResumable] {
            assert!(!k.retryable(), "{k:?}");
        }
        // Wire bytes, and the CLOSED layout [5][retryable][kind][reason].
        assert_eq!((Other.byte(), Unreachable.byte(), Silent.byte(), LoginFailed.byte(), Protocol.byte(), NotResumable.byte()), (0, 1, 5, 10, 17, 21));
        assert_eq!(closed_event(Dropped, "x"), [EV_CLOSED, 1, 2, b'x']);
        assert_eq!(closed_event(Tampered, "y"), [EV_CLOSED, 0, 15, b'y']);
        assert_eq!(serde_json::to_string(&LoginTimeout).unwrap(), "\"loginTimeout\"");
        // kind_of: a Failure's own kind first, then the trust questions, then I/O kinds, else Other.
        let io = |k| anyhow::Error::from(std::io::Error::from(k));
        assert_eq!(kind_of(&io(std::io::ErrorKind::ConnectionReset).context("Couldn't read")), Dropped);
        assert_eq!(kind_of(&io(std::io::ErrorKind::UnexpectedEof)), Dropped);
        assert_eq!(kind_of(&io(std::io::ErrorKind::InvalidData)), Other);
        assert_eq!(kind_of(&anyhow::anyhow!("connection reset by peer, timed out, early eof")), Other, "text never decides");
        assert_eq!(kind_of(&fail(Refused, "reset").context("x")), Refused);
        let u = trust::Unverified { endpoint: "a:1".into(), login: trust::Login::Ard, can_remember: false };
        assert_eq!(kind_of(&u.into()), Unverified);
    }

    /// A server's words can't make a failure retryable (or look like Glance's own question).
    #[tokio::test]
    async fn server_words_dont_change_kind() {
        let reasons =
            ["Connection reset by peer", "timed out", "early eof", "The machine closed the connection.", trust::LOGIN_MARKER, trust::MARKER];
        for reason in reasons {
            let mut h = b"RFB 003.008\n".to_vec();
            h.push(0);
            h.extend((reason.len() as u32).to_be_bytes());
            h.extend(reason.as_bytes());
            let (res, _, _) = attempt(opts_for("words"), quick(2000), move |sr, mut sw| async move {
                sw.write_all(&h).await.unwrap();
                (sr, sw)
            })
            .await;
            assert_eq!(res.err().unwrap().0, FailKind::Refused, "{reason}");
            // 3.3 refusal, and a refused login with the same words.
            let mut h = b"RFB 003.008\n".to_vec();
            h.extend([1, 1]); // None
            h.extend(1u32.to_be_bytes());
            h.extend((reason.len() as u32).to_be_bytes());
            h.extend(reason.as_bytes());
            let mut opts = opts_for("words-login");
            opts.password.clear();
            let (res, _, _) = attempt(opts, quick(2000), move |sr, mut sw| async move {
                sw.write_all(&h).await.unwrap();
                (sr, sw)
            })
            .await;
            let (kind, msg) = res.err().unwrap();
            assert_eq!(kind, FailKind::LoginFailed, "{reason}");
            assert!(!msg.starts_with(trust::LOGIN_MARKER) && !msg.starts_with(trust::MARKER), "{msg}");
        }
    }

    /// SEC-2: once the password (or anything derived from it) is on its way, no failure of that
    /// try is retryable until the server accepts it.
    #[tokio::test]
    async fn nothing_after_credentials_is_retryable() {
        let host = "after-creds";
        trust::ack_for_test(&format!("{host}:5900"), trust::Login::Ard);
        trust::ack_for_test(&format!("{host}:5900"), trust::Login::Vnc);
        let opts = || {
            let mut o = opts_for(host);
            o.tailnet = true; // the remembered choice holds
            o
        };
        // Apple's login: (a) the server closes after reading the reply, (b) it never answers.
        for silent in [false, true] {
            let (res, phase, _) = attempt(opts(), quick(300), move |mut sr, mut sw| async move {
                let mut h = hello(b"RFB 003.889\n", &[30]);
                h.extend(ard_params());
                sw.write_all(&h).await.unwrap();
                let mut got = vec![0u8; 12 + 1 + 144];
                sr.read_exact(&mut got).await.unwrap();
                if silent {
                    tokio::time::sleep(Duration::from_secs(1)).await;
                }
                (sr, sw) // dropping sw afterwards closes the connection
            })
            .await;
            let (kind, msg) = res.err().unwrap();
            assert!(phase.sent() && !phase.accepted());
            assert_eq!(kind, FailKind::LoginFailed, "silent={silent}: {msg}");
            assert!(!kind.retryable());
        }
        // VNC password: same.
        let (res, phase, _) = attempt(opts(), quick(300), |mut sr, mut sw| async move {
            let mut h = hello(b"RFB 003.008\n", &[2]);
            h.extend([9u8; 16]);
            sw.write_all(&h).await.unwrap();
            let mut got = vec![0u8; 12 + 1 + 16];
            sr.read_exact(&mut got).await.unwrap();
            tokio::time::sleep(Duration::from_secs(1)).await;
            (sr, sw)
        })
        .await;
        assert!(phase.sent());
        assert_eq!(res.err().unwrap().0, FailKind::LoginFailed);
    }

    /// Before anything is sent, a connection that breaks stays retryable.
    #[tokio::test]
    async fn eof_before_hello_is_dropped() {
        let (res, phase, _) = attempt(opts_for("eof-hello"), quick(2000), |sr, sw| async move { (sr, sw) }).await;
        // The server hung up without a word.
        let (kind, _) = res.err().unwrap();
        assert!(!phase.sent());
        assert_eq!(kind, FailKind::Dropped);
        assert!(kind.retryable());
    }

    /// Writes the server's side up to a working session with no login: hello, result, ServerInit
    /// (4×4), and reads the client's setup messages.
    async fn serve_none(mut sr: SrvR, mut sw: SrvW) -> (SrvR, SrvW) {
        let mut h = hello(b"RFB 003.008\n", &[1]);
        h.extend(0u32.to_be_bytes());
        sw.write_all(&h).await.unwrap();
        let mut got = [0u8; 12 + 1 + 1]; // version, choice, ClientInit
        sr.read_exact(&mut got).await.unwrap();
        let mut init = vec![0, 4, 0, 4];
        init.extend([0u8; 16]);
        init.extend(1u32.to_be_bytes());
        init.push(b'x');
        sw.write_all(&init).await.unwrap();
        let mut spf = [0u8; 20 + 4];
        sr.read_exact(&mut spf).await.unwrap();
        let n = u16::from_be_bytes([spf[22], spf[23]]) as usize;
        let mut rest = vec![0u8; n * 4 + 10];
        sr.read_exact(&mut rest).await.unwrap();
        (sr, sw)
    }

    /// SEC-7: ServerInit is inside the login limit; a stall there is a (retryable) timeout,
    /// because the login was already accepted.
    #[tokio::test]
    async fn stalled_server_init_times_out() {
        let mut opts = opts_for("stall-init");
        opts.password.clear();
        let (res, phase, _) = attempt(opts, quick(300), |mut sr, mut sw| async move {
            let mut h = hello(b"RFB 003.008\n", &[1]);
            h.extend(0u32.to_be_bytes());
            sw.write_all(&h).await.unwrap();
            let mut got = [0u8; 14];
            sr.read_exact(&mut got).await.unwrap();
            tokio::time::sleep(Duration::from_secs(1)).await; // never sends ServerInit
            (sr, sw)
        })
        .await;
        let (kind, msg) = res.err().unwrap();
        assert!(phase.accepted());
        assert_eq!(kind, FailKind::LoginTimeout, "{msg}");
        assert!(kind.retryable());
    }

    struct FakeProbe(Option<trust::SelfStatus>);
    impl TailscaleProbe for FakeProbe {
        fn self_status(&self) -> std::pin::Pin<Box<dyn std::future::Future<Output = Option<trust::SelfStatus>> + Send + '_>> {
            let s = self.0.clone();
            Box::pin(async move { s })
        }
    }

    /// SEC-1, Q1: an automatic try reuses "Connect anyway" (or "don't warn again") only when
    /// Tailscale is confirmed to carry the socket; when it demonstrably doesn't, nothing at all
    /// is exchanged and the try is retryable.
    #[tokio::test]
    async fn automatic_try_needs_tailscale_to_carry_the_socket() {
        let ip = |s: &str| s.parse::<std::net::IpAddr>().unwrap();
        let me = trust::SelfStatus { running: true, ips: vec![ip("100.101.1.2")] };
        let (peer, ts_local, lan_local) = (ip("100.70.0.9"), ip("100.101.1.2"), ip("192.168.1.20"));
        let v = b"RFB 003.008\n";
        let run = |host: &'static str, local, status: Option<trust::SelfStatus>, mobile: bool, resume| async move {
            let (client, srv) = tokio::io::duplex(1 << 16);
            let (cr, cw) = tokio::io::split(client);
            let (mut sr, mut sw) = tokio::io::split(srv);
            let server = tokio::spawn(async move {
                let mut h = hello(b"RFB 003.889\n", &[30]);
                h.extend(ard_params());
                let _ = sw.write_all(&h).await;
                let mut got = Vec::new();
                let _ = tokio::time::timeout(Duration::from_secs(2), sr.read_to_end(&mut got)).await;
                got
            });
            let mut opts = opts_for(host);
            opts.automatic = true;
            opts.resume = resume;
            let probe = FakeProbe(status);
            let res = tokio::time::timeout(
                Duration::from_millis(500),
                start_over(Box::new(cr), Box::new(cw), peer, local, opts, &probe, mobile, Arc::default()),
            )
            .await;
            let res = match res {
                Ok(Ok(_)) | Err(_) => Ok(()),
                Ok(Err(e)) => Err(kind_of(&e)),
            };
            (res, server.await.unwrap())
        };
        let ard = Some(trust::Login::Ard);
        // Not carried (Tailscale stopped, or the socket left from the LAN): nothing exchanged.
        let stopped = trust::SelfStatus { running: false, ips: me.ips.clone() };
        for (local, status) in [(lan_local, Some(me.clone())), (ts_local, Some(stopped))] {
            let (res, got) = run("auto-off", local, status, false, ard).await;
            assert_eq!(res, Err(FailKind::Unreachable));
            assert!(FailKind::Unreachable.retryable());
            assert!(got.is_empty(), "the server got nothing at all");
        }
        // Can't tell (no CLI): Apple's login stops with the question, nothing past the version.
        let (res, got) = run("auto-unknown", ts_local, None, false, ard).await;
        assert_eq!(res, Err(FailKind::Unverified));
        assert_eq!(got, v);
        // A remembered "don't warn again" counts no more than that.
        trust::ack_for_test("auto-acked:5900", trust::Login::Ard);
        let (res, got) = run("auto-acked", ts_local, None, false, None).await;
        assert_eq!(res, Err(FailKind::Unverified));
        assert_eq!(got, v);
        // Phones: never confirmed, even with a status.
        let (res, got) = run("auto-phone", ts_local, Some(me.clone()), true, ard).await;
        assert_eq!(res, Err(FailKind::Unverified));
        assert_eq!(got, v);
        // Confirmed: the reuse goes (the login type, then the 144-byte reply).
        let (res, got) = run("auto-ok", ts_local, Some(me.clone()), false, ard).await;
        assert!(res.is_ok(), "{res:?}");
        assert_eq!(got.len(), 12 + 1 + 144);
        // Confirmed, but the tab never said "Connect anyway" for it: asks.
        let (res, got) = run("auto-none", ts_local, Some(me), false, None).await;
        assert_eq!(res, Err(FailKind::Unverified));
        assert_eq!(got, v);
    }

    /// Runs a working session against `serve_none` plus `then`; returns the CLOSED events and
    /// what the server read after setup.
    async fn session_ends<F, Fut>(live: Liveness, wait: Duration, then: F) -> (Vec<Vec<u8>>, Vec<u8>, Vec<FailKind>)
    where
        F: FnOnce(SrvR, SrvW) -> Fut + Send + 'static,
        Fut: std::future::Future<Output = Vec<u8>> + Send,
    {
        session_ends_with(live, wait, None, then).await
    }

    /// `session_ends`, where the client's socket reports the server's close as `eof_as`.
    async fn session_ends_with<F, Fut>(
        live: Liveness,
        wait: Duration,
        eof_as: Option<fn() -> std::io::Error>,
        then: F,
    ) -> (Vec<Vec<u8>>, Vec<u8>, Vec<FailKind>)
    where
        F: FnOnce(SrvR, SrvW) -> Fut + Send + 'static,
        Fut: std::future::Future<Output = Vec<u8>> + Send,
    {
        let (client, srv) = tokio::io::duplex(1 << 16);
        let (cr, cw) = tokio::io::split(client);
        let cr: BoxR = match eof_as {
            Some(e) => Box::new(EofAs(cr, e)),
            None => Box::new(cr),
        };
        let (sr, sw) = tokio::io::split(srv);
        let server = tokio::spawn(async move {
            let (sr, sw) = serve_none(sr, sw).await;
            then(sr, sw).await
        });
        let events: Arc<Mutex<Vec<Vec<u8>>>> = Arc::default();
        let ev = events.clone();
        let sink: Sink = Arc::new(move |b| ev.lock().unwrap().push(b));
        let ends: Arc<Mutex<Vec<FailKind>>> = Arc::default();
        let en = ends.clone();
        let mut opts = opts_for("ends");
        opts.password.clear();
        let limits = Limits { handshake: Duration::from_secs(5), liveness: live };
        let session = start_on_with(
            cr,
            Box::new(cw),
            opts,
            sink,
            Arc::new(|_| {}),
            Arc::new(move |k| en.lock().unwrap().push(k)),
            Arc::default(),
            limits,
        )
        .await
        .expect("session");
        tokio::time::sleep(wait).await;
        let closed: Vec<_> = events.lock().unwrap().iter().filter(|e| e[0] == EV_CLOSED).cloned().collect();
        let ended = session.ended();
        drop(session);
        let got = tokio::time::timeout(Duration::from_secs(3), server).await.unwrap().unwrap();
        assert_eq!(ended, !closed.is_empty());
        let ends = ends.lock().unwrap().clone();
        (closed, got, ends)
    }

    fn slow() -> Liveness {
        Liveness { tick: Duration::from_millis(20), probe: Duration::from_secs(30), silent: Duration::from_secs(60) }
    }

    /// Reads like the inner reader, but its end comes as the error `.1` makes.
    struct EofAs<R>(R, fn() -> std::io::Error);

    impl<R: AsyncRead + Unpin> AsyncRead for EofAs<R> {
        fn poll_read(
            mut self: std::pin::Pin<&mut Self>,
            cx: &mut std::task::Context<'_>,
            buf: &mut tokio::io::ReadBuf<'_>,
        ) -> std::task::Poll<std::io::Result<()>> {
            let before = buf.filled().len();
            match std::pin::Pin::new(&mut self.0).poll_read(cx, buf) {
                std::task::Poll::Ready(Ok(())) if buf.filled().len() == before && buf.remaining() > 0 => {
                    std::task::Poll::Ready(Err((self.1)()))
                }
                other => other,
            }
        }
    }

    /// R-1: once the session is established, any failure of the socket is a lost connection
    /// (retried), whatever kind the OS gives it. Before that, and between sending the password
    /// and the answer, the earlier rules hold.
    #[tokio::test]
    async fn mid_session_socket_errors_are_dropped() {
        use std::io::{Error, ErrorKind as K};
        let errors: [fn() -> Error; 5] = [
            || K::HostUnreachable.into(),
            || K::NetworkUnreachable.into(),
            || K::NetworkDown.into(),
            || K::AddrNotAvailable.into(),
            || Error::other("an error the OS gave no kind"), // e.g. WSAENETRESET
        ];
        for make in errors {
            let (closed, _, ends) = session_ends_with(slow(), Duration::from_millis(200), Some(make), |sr, sw| async move {
                let mut sw = sw;
                let _ = sw.shutdown().await;
                drop(sr);
                Vec::new()
            })
            .await;
            assert_eq!(closed.len(), 1, "{}", make());
            assert_eq!(&closed[0][..3], &[EV_CLOSED, 1, FailKind::Dropped.byte()], "{}", make());
            assert_eq!(&closed[0][3..], b"The machine closed the connection.");
            assert_eq!(ends, [FailKind::Dropped]);
        }
        // The same errors before the session: still only the design's six kinds are retried.
        let unreachable = anyhow::Error::from(Error::from(K::HostUnreachable)).context("Couldn't read");
        assert_eq!(kind_of(&unreachable), FailKind::Other);
        // And after the password was sent, nothing is retried.
        let phase = Phase::default();
        phase.mark_sent();
        let e = attempt_failure(anyhow::Error::from(Error::from(K::ConnectionReset)), &phase);
        assert_eq!(kind_of(&e), FailKind::LoginFailed);
        // What isn't the socket keeps its own kind mid-session.
        let (k, _) = end_kind(&Err(fail(FailKind::Protocol, "Unexpected message type 99")), &Phase::default());
        assert_eq!(k, FailKind::Protocol);
        let (k, _) = end_kind(&Err(anyhow::anyhow!("Corrupt zlib data")), &Phase::default());
        assert_eq!(k, FailKind::Other);
    }

    /// FR-9 and the session's end kinds: decided where they happen, one CLOSED each.
    #[tokio::test]
    async fn session_end_kinds() {
        // A clean close between messages.
        let (closed, _, ends) = session_ends(slow(), Duration::from_millis(200), |sr, sw| async move {
            let mut sw = sw;
            let _ = sw.shutdown().await;
            drop(sr);
            Vec::new()
        })
        .await;
        assert_eq!(closed.len(), 1);
        assert_eq!(&closed[0][..3], &[EV_CLOSED, 1, FailKind::Closed.byte()]);
        assert_eq!(ends, [FailKind::Closed]);
        // Gone in the middle of a message: dropped, with Glance's own words.
        let (closed, _, _) = session_ends(slow(), Duration::from_millis(200), |sr, mut sw| async move {
            sw.write_all(&[0, 0]).await.unwrap(); // half a FramebufferUpdate header
            let mut sw = sw;
            let _ = sw.shutdown().await;
            drop(sr);
            Vec::new()
        })
        .await;
        assert_eq!(&closed[0][..3], &[EV_CLOSED, 1, FailKind::Dropped.byte()]);
        assert_eq!(&closed[0][3..], b"The machine closed the connection.");
        // Something that isn't RFB: not retried.
        let (closed, _, _) = session_ends(slow(), Duration::from_millis(200), |sr, mut sw| async move {
            sw.write_all(&[99]).await.unwrap();
            tokio::time::sleep(Duration::from_millis(400)).await;
            let mut sw = sw;
            let _ = sw.shutdown().await;
            drop(sr);
            Vec::new()
        })
        .await;
        assert_eq!(closed.len(), 1);
        assert_eq!(&closed[0][..3], &[EV_CLOSED, 0, FailKind::Protocol.byte()]);
    }

    fn fast() -> Liveness {
        Liveness { tick: Duration::from_millis(20), probe: Duration::from_millis(150), silent: Duration::from_millis(400) }
    }

    /// A probe request is a non-incremental 1×1 FramebufferUpdateRequest.
    const PROBE: [u8; 10] = [3, 0, 0, 0, 0, 0, 0, 1, 0, 1];

    /// FR-9: a server that goes quiet gets one probe, then the session ends as `silent` (one
    /// CLOSED) and its socket is closed.
    #[tokio::test]
    async fn silent_server_is_noticed() {
        let (closed, got, ends) = session_ends(fast(), Duration::from_millis(900), |mut sr, sw| async move {
            // Reads everything the client sends until it closes the connection.
            let mut got = Vec::new();
            let _ = tokio::time::timeout(Duration::from_secs(3), sr.read_to_end(&mut got)).await;
            drop(sw);
            got
        })
        .await;
        assert_eq!(closed.len(), 1, "one CLOSED");
        assert_eq!(&closed[0][..3], &[EV_CLOSED, 1, FailKind::Silent.byte()]);
        assert_eq!(ends, [FailKind::Silent]);
        assert_eq!(got, PROBE, "exactly one probe outstanding, then the socket closed");
    }

    /// A server that answers the probe keeps the session up.
    #[tokio::test]
    async fn answering_server_stays_up() {
        let (closed, got, _) = session_ends(fast(), Duration::from_millis(1200), |mut sr, mut sw| async move {
            let mut got = Vec::new();
            loop {
                let mut req = [0u8; 10];
                if sr.read_exact(&mut req).await.is_err() {
                    return got;
                }
                got.extend(req);
                if req == PROBE {
                    sw.write_all(&[0, 0, 0, 0]).await.unwrap(); // an empty update
                }
            }
        })
        .await;
        assert!(closed.is_empty(), "still connected: {:?}", closed.iter().map(|c| String::from_utf8_lossy(c).into_owned()).collect::<Vec<_>>());
        assert!(got.chunks(10).filter(|c| *c == PROBE).count() >= 2, "probed and answered more than once");
    }

    /// SEC-8: the password (and username) never show in Debug output or errors.
    #[test]
    fn connect_options_debug_hides_password() {
        let dbg = format!("{:?} {:#?}", opts_for("dbg"), opts_for("dbg"));
        assert!(!dbg.contains("s3cret") && !dbg.contains("alice"), "{dbg}");
        assert!(dbg.contains("[hidden]"));
    }

    #[tokio::test]
    async fn no_secret_in_errors() {
        let mut msgs = Vec::new();
        // The question before an unverified login, a refused login, a login with no answer.
        let (r, _, _) = attempt(opts_for("secret-1"), quick(300), |sr, mut sw| async move {
            sw.write_all(&hello(b"RFB 003.008\n", &[30])).await.unwrap();
            (sr, sw)
        })
        .await;
        msgs.push(r.err().unwrap().1);
        trust::ack_for_test("secret-2:5900", trust::Login::Vnc);
        let mut o = opts_for("secret-2");
        o.tailnet = true;
        let (r, _, _) = attempt(o.clone(), quick(300), |mut sr, mut sw| async move {
            let mut h = hello(b"RFB 003.008\n", &[2]);
            h.extend([1u8; 16]);
            h.extend(1u32.to_be_bytes());
            h.extend(0u32.to_be_bytes());
            sw.write_all(&h).await.unwrap();
            let mut got = [0u8; 29];
            let _ = sr.read_exact(&mut got).await;
            (sr, sw)
        })
        .await;
        msgs.push(r.err().unwrap().1);
        let (r, _, _) = attempt(o, quick(200), |mut sr, mut sw| async move {
            let mut h = hello(b"RFB 003.008\n", &[2]);
            h.extend([1u8; 16]);
            sw.write_all(&h).await.unwrap();
            let mut got = [0u8; 29];
            let _ = sr.read_exact(&mut got).await;
            tokio::time::sleep(Duration::from_millis(600)).await;
            (sr, sw)
        })
        .await;
        msgs.push(r.err().unwrap().1);
        msgs.push(String::from_utf8_lossy(&closed_event(FailKind::LoginFailed, &msgs[1])).into_owned());
        for m in &msgs {
            assert!(!m.contains("s3cret") && !m.contains("alice"), "{m}");
        }
    }
}
