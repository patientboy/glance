//! RFB 3.8 server for one viewer: version and security handshake, ServerInit, then a reader
//! (viewer → us: formats, encodings, requests, keys, pointer, clipboard) and an update loop
//! (us → viewer: framebuffer updates, cursor, clipboard). Platform-independent: the screen
//! comes from `Screen`, and keys and pointer go to an `Input`.

use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::{bail, Context, Result};
use rand::RngCore;
use tokio::io::{AsyncRead, AsyncWrite, AsyncWriteExt};
use tokio::sync::mpsc;

use super::encode::{self, Zrle};
use super::tight::{self, Tight};
use super::fb::{Cursor, Pending, Rect, Screen, ViewerHandle};
use super::pixel::PixelFormat;
use crate::rfb::auth::vnc_response;
use crate::rfb::io::Rd;

const CURSOR: i32 = -239;
const DESKTOP_SIZE: i32 = -223;
/// At most 30 updates a second to one viewer; slower when its connection can't keep up.
const MIN_INTERVAL: Duration = Duration::from_millis(33);
const MAX_INTERVAL: Duration = Duration::from_millis(500);

/// Where a viewer's keys, pointer and clipboard go.
pub trait Input: Send + Sync {
    fn key(&self, down: bool, keysym: u32);
    fn pointer(&self, mask: u8, x: u16, y: u16);
    fn clipboard(&self, text: String);
    /// The viewer left: release anything it still holds down.
    fn disconnected(&self) {}
}

#[derive(Clone, Debug)]
pub struct ServerConfig {
    /// The desktop name viewers show.
    pub name: String,
    /// VNC password; `None` offers no authentication (access is checked before this).
    pub password: Option<String>,
    /// Ignore keys and pointer.
    pub view_only: bool,
}

/// Serves one viewer until it disconnects.
pub async fn serve<S>(stream: S, screen: Arc<Screen>, input: Arc<dyn Input>, cfg: ServerConfig) -> Result<()>
where
    S: AsyncRead + AsyncWrite + Send + Unpin + 'static,
{
    let (r, mut w) = tokio::io::split(stream);
    let mut rd = Rd::new(r);
    tokio::time::timeout(Duration::from_secs(30), handshake(&mut rd, &mut w, &cfg))
        .await
        .context("Timed out during login")??;

    let _shared = rd.u8().await?; // ClientInit: we always share.
    let viewer = screen.join();
    let (fw, fh) = screen.size();
    let mut init = Vec::with_capacity(24 + cfg.name.len());
    init.extend(fw.to_be_bytes());
    init.extend(fh.to_be_bytes());
    init.extend(PixelFormat::NATIVE.to_bytes());
    init.extend((cfg.name.len() as u32).to_be_bytes());
    init.extend(cfg.name.as_bytes());
    w.write_all(&init).await?;
    w.flush().await?;

    let (tx, rx) = mpsc::unbounded_channel();
    let updates = tokio::spawn(update_loop(w, viewer, rx));
    let result = read_loop(&mut rd, &tx, input.as_ref(), cfg.view_only).await;
    drop(tx);
    // The update loop ends with the channel; give it a moment to report its own error.
    let sent = tokio::time::timeout(Duration::from_secs(1), updates).await;
    input.disconnected();
    result?;
    match sent {
        Ok(Ok(r)) => r,
        _ => Ok(()),
    }
}

async fn handshake<R, W>(rd: &mut Rd<R>, w: &mut W, cfg: &ServerConfig) -> Result<()>
where
    R: AsyncRead + Unpin,
    W: AsyncWrite + Unpin,
{
    w.write_all(b"RFB 003.008\n").await?;
    w.flush().await?;
    let ver = rd.bytes(12).await?;
    if &ver[..4] != b"RFB " {
        bail!("Not a VNC viewer");
    }
    let minor = std::str::from_utf8(&ver[8..11]).ok().and_then(|s| s.parse::<u32>().ok()).unwrap_or(0);
    let minor = match minor {
        0..=6 => 3,
        7 => 7,
        _ => 8,
    };
    let offered: u8 = if cfg.password.is_some() { 2 } else { 1 };
    if minor >= 7 {
        w.write_all(&[1, offered]).await?;
        w.flush().await?;
        let chosen = rd.u8().await?;
        if chosen != offered {
            fail(w, minor, "Unsupported security type").await?;
            bail!("Viewer chose security type {chosen}");
        }
    } else {
        w.write_all(&(offered as u32).to_be_bytes()).await?;
    }
    if let Some(pw) = &cfg.password {
        let mut challenge = [0u8; 16];
        rand::thread_rng().fill_bytes(&mut challenge);
        w.write_all(&challenge).await?;
        w.flush().await?;
        let mut answer = [0u8; 16];
        rd.fill(&mut answer).await?;
        if answer != vnc_response(pw, &challenge) {
            fail(w, minor, "Wrong password").await?;
            bail!("Wrong password");
        }
        w.write_all(&0u32.to_be_bytes()).await?;
    } else if minor >= 8 {
        w.write_all(&0u32.to_be_bytes()).await?;
    }
    w.flush().await?;
    Ok(())
}

async fn fail<W: AsyncWrite + Unpin>(w: &mut W, minor: u32, reason: &str) -> Result<()> {
    w.write_all(&1u32.to_be_bytes()).await?;
    if minor >= 8 {
        w.write_all(&(reason.len() as u32).to_be_bytes()).await?;
        w.write_all(reason.as_bytes()).await?;
    }
    w.flush().await?;
    Ok(())
}

/// What the reader tells the update loop.
enum Ctl {
    Format(PixelFormat),
    Encodings(Vec<i32>),
    Request { incremental: bool, rect: Rect },
}

async fn read_loop<R: AsyncRead + Unpin>(
    rd: &mut Rd<R>,
    tx: &mpsc::UnboundedSender<Ctl>,
    input: &dyn Input,
    view_only: bool,
) -> Result<()> {
    loop {
        let t = match rd.u8().await {
            Ok(t) => t,
            Err(e) if e.kind() == std::io::ErrorKind::UnexpectedEof => return Ok(()),
            Err(e) => return Err(e.into()),
        };
        match t {
            0 => {
                rd.skip(3).await?;
                let mut b = [0u8; 16];
                rd.fill(&mut b).await?;
                let _ = tx.send(Ctl::Format(PixelFormat::parse(&b)?));
            }
            2 => {
                rd.skip(1).await?;
                let n = rd.u16().await? as usize;
                let mut list = Vec::with_capacity(n);
                for _ in 0..n {
                    list.push(rd.i32().await?);
                }
                let _ = tx.send(Ctl::Encodings(list));
            }
            3 => {
                let incremental = rd.u8().await? != 0;
                let rect = Rect::new(rd.u16().await?, rd.u16().await?, rd.u16().await?, rd.u16().await?);
                let _ = tx.send(Ctl::Request { incremental, rect });
            }
            4 => {
                let down = rd.u8().await? != 0;
                rd.skip(2).await?;
                let key = rd.u32().await?;
                if !view_only {
                    input.key(down, key);
                }
            }
            5 => {
                let mask = rd.u8().await?;
                let (x, y) = (rd.u16().await?, rd.u16().await?);
                if !view_only {
                    input.pointer(mask, x, y);
                }
            }
            6 => {
                rd.skip(3).await?;
                let len = rd.u32().await?;
                // A negative length is the Extended Clipboard protocol, which we don't offer.
                let n = (len as i32).unsigned_abs() as usize;
                if n > 16 << 20 {
                    bail!("Clipboard text too large");
                }
                let data = rd.bytes(n).await?;
                if (len as i32) >= 0 && !view_only {
                    input.clipboard(data.iter().map(|&b| b as char).collect());
                }
            }
            other => bail!("Unsupported message type {other} from viewer"),
        }
    }
}

struct Encoders {
    pf: PixelFormat,
    /// The viewer's encodings, in its order of preference.
    encodings: Vec<i32>,
    zrle: Zrle,
    tight: Tight,
    /// JPEG quality (Tight) when the viewer sent a quality level.
    jpeg: Option<u8>,
}

impl Encoders {
    fn new() -> Self {
        Self { pf: PixelFormat::NATIVE, encodings: Vec::new(), zrle: Zrle::new(6), tight: Tight::new(6), jpeg: None }
    }
    fn supports(&self, e: i32) -> bool {
        self.encodings.contains(&e)
    }
    fn set_encodings(&mut self, list: Vec<i32>) {
        // Pseudo-encodings: JPEG quality level 0–9 (-32…-23) and compression level 0–9 (-256…-247).
        self.jpeg = list.iter().find(|e| (-32..=-23).contains(*e)).map(|e| tight::jpeg_quality(e + 32));
        let level = list.iter().find(|e| (-256..=-247).contains(*e)).map(|e| (e + 256) as u32);
        if let Some(level) = level {
            self.tight.set_level(level);
        }
        self.encodings = list;
    }
    /// The first encoding the viewer prefers that we can produce for its pixel format.
    fn pick(&self) -> i32 {
        let tight_ok = self.pf.tight_rgb();
        self.encodings
            .iter()
            .copied()
            .find(|e| *e == encode::ZRLE || (*e == tight::TIGHT && tight_ok))
            .unwrap_or(encode::RAW)
    }
}

async fn update_loop<W: AsyncWrite + Unpin>(mut w: W, viewer: ViewerHandle, mut rx: mpsc::UnboundedReceiver<Ctl>) -> Result<()> {
    let mut enc = Some(Encoders::new());
    let mut want: Option<Rect> = None;
    let mut last = Instant::now() - MIN_INTERVAL;
    let mut interval = MIN_INTERVAL;
    let apply = |c: Ctl, want: &mut Option<Rect>, enc: &mut Option<Encoders>| {
        let enc = enc.as_mut().expect("encoders are back after each update");
        match c {
            Ctl::Format(pf) => {
                enc.pf = pf;
                // Everything already sent is in the old format: resend it all.
                viewer.mark(Rect::new(0, 0, u16::MAX, u16::MAX));
            }
            Ctl::Encodings(list) => enc.set_encodings(list),
            Ctl::Request { incremental, rect } => {
                if !incremental {
                    viewer.mark(rect);
                }
                *want = Some(rect);
            }
        }
    };
    loop {
        while let Ok(c) = rx.try_recv() {
            apply(c, &mut want, &mut enc);
        }
        if let Some(text) = viewer.take_clipboard() {
            let bytes: Vec<u8> = text.chars().map(|c| if (c as u32) < 256 { c as u8 } else { b'?' }).collect();
            let mut msg = vec![3, 0, 0, 0];
            msg.extend((bytes.len() as u32).to_be_bytes());
            msg.extend(bytes);
            w.write_all(&msg).await?;
            w.flush().await?;
        }
        let Some(rect) = want else {
            match rx.recv().await {
                Some(c) => apply(c, &mut want, &mut enc),
                None => return Ok(()),
            }
            continue;
        };
        if !viewer.has_pending(&rect) {
            tokio::select! {
                c = rx.recv() => match c {
                    Some(c) => apply(c, &mut want, &mut enc),
                    None => return Ok(()),
                },
                _ = viewer.wait(&rect) => {}
            }
            continue;
        }
        let next = last + interval;
        if Instant::now() < next {
            tokio::time::sleep_until(tokio::time::Instant::from_std(next)).await;
        }
        let p = viewer.take(&rect);
        if p.is_empty() {
            continue; // only clipboard text was waiting
        }
        // Encoding is CPU work: keep it off the async threads.
        let mut e = enc.take().expect("encoders");
        let (msg, e) = tokio::task::spawn_blocking(move || {
            let m = update_message(&p, &mut e);
            (m, e)
        })
        .await?;
        enc = Some(e);
        let started = Instant::now();
        w.write_all(&msg).await?;
        w.flush().await?;
        last = Instant::now();
        // A slow write means the connection is backed up: space updates out to match.
        interval = (last - started).mul_f32(1.5).clamp(MIN_INTERVAL, MAX_INTERVAL);
        want = None;
    }
}

/// Builds one FramebufferUpdate message.
fn update_message(p: &Pending, enc: &mut Encoders) -> Vec<u8> {
    let mut body = Vec::new();
    let mut count: u16 = 0;
    let mut head = |body: &mut Vec<u8>, r: Rect, e: i32| {
        count += 1;
        for v in [r.x, r.y, r.w, r.h] {
            body.extend(v.to_be_bytes());
        }
        body.extend(e.to_be_bytes());
    };
    if p.resized && enc.supports(DESKTOP_SIZE) {
        head(&mut body, Rect::new(0, 0, p.size.0, p.size.1), DESKTOP_SIZE);
    }
    if let Some(c) = &p.cursor {
        if enc.supports(CURSOR) && c.w > 0 && c.h > 0 {
            head(&mut body, Rect::new(c.hot_x, c.hot_y, c.w, c.h), CURSOR);
            cursor_data(c, &enc.pf, &mut body);
        }
    }
    let e = enc.pick();
    for (r, px) in &p.rects {
        match e {
            tight::TIGHT => {
                for (sub, data) in enc.tight.encode(*r, px, enc.jpeg) {
                    head(&mut body, sub, e);
                    body.extend(data);
                }
            }
            encode::ZRLE => {
                head(&mut body, *r, e);
                enc.zrle.encode(&enc.pf, r.w as usize, r.h as usize, px, &mut body);
            }
            _ => {
                head(&mut body, *r, e);
                encode::raw(&enc.pf, px, &mut body);
            }
        }
    }
    let mut msg = Vec::with_capacity(body.len() + 4);
    msg.extend([0, 0]);
    msg.extend(count.to_be_bytes());
    msg.extend(body);
    msg
}

/// Cursor pseudo-encoding: pixels in the viewer's format, then a 1-bit mask (alpha ≥ 128).
fn cursor_data(c: &Cursor, pf: &PixelFormat, out: &mut Vec<u8>) {
    let (w, h) = (c.w as usize, c.h as usize);
    for p in c.rgba.chunks_exact(4) {
        pf.put(pf.value((p[0] as u32) << 16 | (p[1] as u32) << 8 | p[2] as u32), out);
    }
    let row = w.div_ceil(8);
    for y in 0..h {
        let mut bits = vec![0u8; row];
        for x in 0..w {
            if c.rgba[(y * w + x) * 4 + 3] >= 128 {
                bits[x / 8] |= 0x80 >> (x % 8);
            }
        }
        out.extend(bits);
    }
}
