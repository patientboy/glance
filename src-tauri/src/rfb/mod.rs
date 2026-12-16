//! RFB (VNC) client session: handshake, auth, and the update loop.

pub(crate) mod auth;
pub(crate) mod batch;
pub(crate) mod decode;
pub(crate) mod io;
mod secure;
pub mod trust;

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::{anyhow, bail, Context, Result};
use serde::Deserialize;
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

#[derive(Debug, Clone, Deserialize)]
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
    /// Whether the connected address is a Tailscale one. Set from the socket, never by the app.
    #[serde(skip)]
    pub tailnet: bool,
}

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
}

impl Session {
    pub fn send(&self, m: Out) {
        let _ = self.tx.send(m);
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        for t in &self.tasks {
            t.abort();
        }
    }
}

pub async fn start(opts: ConnectOptions, sink: Sink, clip: ClipSink) -> Result<Session> {
    let target = format!("{}:{}", opts.host, opts.port);
    let stream = tokio::time::timeout(Duration::from_secs(10), TcpStream::connect((opts.host.as_str(), opts.port)))
        .await
        .map_err(|_| anyhow!("Timed out reaching {target}. Is the machine online and Screen Sharing on?"))?
        .with_context(|| format!("Couldn't reach {target}"))?;
    stream.set_nodelay(true)?;
    let mut opts = opts;
    opts.tailnet = stream.peer_addr().is_ok_and(|a| trust::is_tailnet(a.ip()));
    let (r, w) = stream.into_split();
    start_on(Box::new(r), Box::new(w), opts, sink, clip).await
}

/// Run a session over any byte stream (split out so tests can drive it with a fake server).
pub async fn start_on(r: BoxR, w: BoxW, opts: ConnectOptions, sink: Sink, clip: ClipSink) -> Result<Session> {
    let (mut rd, mut w, crypto_tasks) = tokio::time::timeout(Duration::from_secs(45), handshake(Rd::new(r), w, &opts))
        .await
        .map_err(|_| anyhow!("Timed out while logging in"))??;

    // ClientInit (shared: don't kick other viewers) â†’ ServerInit.
    w.write_all(&[1]).await?;
    let width = rd.u16().await?;
    let height = rd.u16().await?;
    rd.skip(16).await?; // server's native pixel format; we override it below
    let name_len = rd.u32().await? as usize;
    if name_len > 1 << 20 {
        bail!("Server sent an invalid desktop name");
    }
    let name = String::from_utf8_lossy(&rd.bytes(name_len).await?).into_owned();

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
    let reader = tokio::spawn(reader_task(rd, tx.clone(), sink.clone(), clip, width, height, stats.clone()));
    let ticker = tokio::spawn(stats_loop(stats, sink));
    let mut tasks = vec![writer.abort_handle(), reader.abort_handle(), ticker.abort_handle()];
    tasks.extend(crypto_tasks);
    Ok(Session { tx, tasks })
}

/// Version + security handshake. Encrypted logins replace the streams, so they're returned.
async fn handshake(mut rd: Rd<BoxR>, mut w: BoxW, opts: &ConnectOptions) -> Result<(Rd<BoxR>, BoxW, Vec<AbortHandle>)> {
    let ver = rd.bytes(12).await.context("The server closed the connection before saying hello")?;
    if &ver[..4] != b"RFB " {
        bail!("That port isn't a VNC server");
    }
    let num = |s: &[u8]| std::str::from_utf8(s).ok().and_then(|s| s.parse::<u32>().ok()).unwrap_or(0);
    let (major, minor) = (num(&ver[4..7]), num(&ver[8..11]));
    // Apple advertises 3.889; we speak plain 3.8, which it accepts.
    let minor = if major > 3 || minor >= 8 { 8 } else if minor == 7 { 7 } else { 3 };
    w.write_all(format!("RFB 003.{minor:03}\n").as_bytes()).await?;

    let endpoint = trust::endpoint(&opts.host, opts.port);
    // A server that proved its identity before must keep doing so: otherwise anything at its
    // address could offer a login without one (VNC password, Apple's, none) and get the password.
    let pinned = trust::pinned(&endpoint);
    let downgrade = |offered: &[u8]| {
        anyhow!(
            "Not connected: this server proved its identity with an encrypted login before, but now offers only \
             logins that can't (security types {offered:?}). Your password wasn't sent. If you changed the \
             server's settings on purpose, use Forget server identity in this machine's settings."
        )
    };

    let grant: Option<trust::LoginGrant>;
    let chosen: u8 = if minor >= 7 {
        let n = rd.u8().await? as usize;
        if n == 0 {
            bail!("Server refused the connection: {}", read_reason(&mut rd).await?);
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
            bail!("This Mac needs your macOS username and password.")
        } else if has(2) || has(secure::RA2) || has(secure::RA2_256) {
            bail!("This server needs a password.")
        } else {
            bail!("No supported login method (server offers security types {types:?})")
        };
        // A login without server identity goes only with the person's say-so (checked before
        // even naming the login to the server).
        grant = weak_login_grant(chosen, &endpoint, opts)?;
        w.write_all(&[chosen]).await?;
        chosen
    } else {
        let t = match rd.u32().await? {
            0 => bail!("Server refused the connection: {}", read_reason(&mut rd).await?),
            t @ (1 | 2) if pinned.is_none() => t as u8,
            t @ (1 | 2) => return Err(downgrade(&[t as u8])),
            t => bail!("Unsupported security type {t}"),
        };
        grant = weak_login_grant(t, &endpoint, opts)?;
        t
    };

    let mut tasks = Vec::new();
    let expect = secure::Expect { endpoint: &endpoint, approved: opts.trust.as_deref() };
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
                bail!("Not connected: this login wasn't approved");
            }
            let mut challenge = [0u8; 16];
            rd.fill(&mut challenge).await?;
            w.write_all(&auth::vnc_response(&opts.password, &challenge)).await?;
        }
        30 => {
            if !grant.as_ref().is_some_and(|g| g.login() == trust::Login::Ard) {
                bail!("Not connected: this login wasn't approved");
            }
            let generator = rd.u16().await?;
            let key_len = rd.u16().await? as usize;
            if !(16..=1024).contains(&key_len) {
                bail!("Unexpected ARD key length {key_len}");
            }
            let prime = rd.bytes(key_len).await?;
            let server_pub = rd.bytes(key_len).await?;
            let reply = auth::ard_response(generator, &prime, &server_pub, &opts.username, &opts.password);
            let mut msg = reply.ciphertext.to_vec();
            msg.extend(reply.client_pub);
            w.write_all(&msg).await?;
        }
        _ => unreachable!(),
    }
    w.flush().await?;

    if chosen != 1 || minor >= 8 {
        let result = rd.u32().await.map_err(|_| anyhow!("Login failed. Check your username and password."))?;
        if result != 0 {
            let reason = if minor >= 8 { read_reason(&mut rd).await.unwrap_or_default() } else { String::new() };
            if reason.is_empty() {
                bail!("Login failed. Check your username and password.");
            }
            bail!("Login failed: {reason}");
        }
    }
    Ok((rd, w, tasks))
}

/// For a login without server identity (Apple's, VNC password): the person's permission to send
/// it, or the question for them. Other logins need none.
fn weak_login_grant(chosen: u8, endpoint: &str, opts: &ConnectOptions) -> Result<Option<trust::LoginGrant>> {
    let login = match chosen {
        30 => trust::Login::Ard,
        2 => trust::Login::Vnc,
        _ => return Ok(None),
    };
    trust::check_login(endpoint, login, opts.unverified.as_ref(), opts.tailnet).map(Some)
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

async fn reader_task<R: AsyncRead + Unpin>(
    rd: Rd<R>,
    tx: mpsc::UnboundedSender<Out>,
    sink: Sink,
    clip: ClipSink,
    w: u16,
    h: u16,
    stats: Arc<Stats>,
) {
    let reason = match read_loop(rd, &tx, &sink, &clip, w, h, &stats).await {
        Ok(()) => "The connection was closed.".to_string(),
        Err(e) => {
            let msg = format!("{e:#}");
            if msg.contains("early eof") || msg.contains("forcibly closed") || msg.contains("reset") {
                "The Mac closed the connection.".to_string()
            } else {
                msg
            }
        }
    };
    stats.closed.store(true, Ordering::Relaxed);
    sink(closed_event(&reason));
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
            other => bail!("Unexpected message type {other} from server"),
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
        other => bail!("Server used an encoding we didn't ask for ({other})"),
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
            tailnet: false,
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
}
