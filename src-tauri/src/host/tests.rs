//! Loopback tests: Glance's own client connected to the server over an in-memory pipe.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use tokio::io::{AsyncReadExt, AsyncWriteExt};

use super::fb::{Cursor, Rect, Screen};
use super::pixel::PixelFormat;
use super::server::{serve, Input, ServerConfig};
use crate::rfb::batch::*;
use crate::rfb::{self, ClipSink, ConnectOptions, Out, Quality, Session, Sink};

#[derive(Default)]
struct Recorder {
    keys: Mutex<Vec<(bool, u32)>>,
    pointer: Mutex<Vec<(u8, u16, u16)>>,
    clips: Mutex<Vec<String>>,
}

impl Input for Recorder {
    fn key(&self, down: bool, keysym: u32) {
        self.keys.lock().unwrap().push((down, keysym));
    }
    fn pointer(&self, mask: u8, x: u16, y: u16) {
        self.pointer.lock().unwrap().push((mask, x, y));
    }
    fn clipboard(&self, text: String) {
        self.clips.lock().unwrap().push(text);
    }
}

/// Flat areas, two-colour "text", a few colours in bands, and noise.
fn pattern(w: usize, h: usize, seed: u32) -> Vec<u32> {
    (0..w * h)
        .map(|i| {
            let (x, y) = (i % w, i / w);
            match x * 4 / w {
                0 => 0x204080 ^ seed,
                1 => if (x / 2 + y) % 3 == 0 { 0xF0F0F0 } else { 0x101010 },
                2 => [0xC03030, 0x30C030, 0x3030C0][(y / 5 + seed as usize) % 3],
                _ => ((i as u32 ^ seed).wrapping_mul(2654435761) >> 8) & 0xFF_FFFF,
            }
        })
        .collect()
}

fn fill_screen(screen: &Screen, seed: u32) {
    screen.update(|f| {
        f.px = pattern(f.w as usize, f.h as usize, seed);
        vec![f.bounds()]
    });
}

/// The client's view, rebuilt from its UI events.
#[derive(Default)]
struct Canvas {
    w: usize,
    h: usize,
    px: Vec<u32>,
    cursor: Option<(u16, u16, u16, u16)>,
}

impl Canvas {
    fn apply(&mut self, ev: &[u8]) {
        let u16at = |o: usize| u16::from_le_bytes([ev[o], ev[o + 1]]) as usize;
        match ev[0] {
            EV_INIT => {
                (self.w, self.h) = (u16at(1), u16at(3));
                self.px = vec![0; self.w * self.h];
            }
            EV_BATCH => {
                let n = u32::from_le_bytes(ev[1..5].try_into().unwrap());
                let mut o = 5;
                for _ in 0..n {
                    let kind = ev[o];
                    let (x, y, w, h) = (u16at(o + 1), u16at(o + 3), u16at(o + 5), u16at(o + 7));
                    o += 9;
                    match kind {
                        K_PIXELS => {
                            for i in 0..w * h {
                                let p = &ev[o + i * 4..o + i * 4 + 4];
                                self.px[(y + i / w) * self.w + x + i % w] = (p[0] as u32) << 16 | (p[1] as u32) << 8 | p[2] as u32;
                            }
                            o += w * h * 4;
                        }
                        K_FILL => {
                            let c = (ev[o] as u32) << 16 | (ev[o + 1] as u32) << 8 | ev[o + 2] as u32;
                            for yy in y..y + h {
                                for xx in x..x + w {
                                    self.px[yy * self.w + xx] = c;
                                }
                            }
                            o += 4;
                        }
                        K_COPY => o += 4,
                        K_RESIZE => {
                            (self.w, self.h) = (w, h);
                            self.px = vec![0; w * h];
                        }
                        K_CURSOR => {
                            self.cursor = Some((x as u16, y as u16, w as u16, h as u16));
                            o += w * h * 4;
                        }
                        K_SCREENS => o += x * 8,
                        k => panic!("unknown record {k}"),
                    }
                }
            }
            _ => {}
        }
    }
}

struct Rig {
    session: Session,
    events: Arc<Mutex<Vec<Vec<u8>>>>,
    clips_in: Arc<Mutex<Vec<String>>>,
    input: Arc<Recorder>,
    canvas: Canvas,
    seen: usize,
}

impl Rig {
    async fn connect(screen: Arc<Screen>, server_pw: Option<&str>, client_pw: &str, quality: Quality) -> anyhow::Result<Rig> {
        let (a, b) = tokio::io::duplex(1 << 20);
        let input = Arc::new(Recorder::default());
        let cfg = ServerConfig { name: "Test PC".into(), password: server_pw.map(Into::into), view_only: false };
        let inp: Arc<dyn Input> = input.clone();
        tokio::spawn(async move {
            let _ = serve(b, screen, inp, cfg).await;
        });
        let events: Arc<Mutex<Vec<Vec<u8>>>> = Arc::default();
        let ev = events.clone();
        let sink: Sink = Arc::new(move |b| ev.lock().unwrap().push(b));
        let clips_in: Arc<Mutex<Vec<String>>> = Arc::default();
        let ci = clips_in.clone();
        let clip: ClipSink = Arc::new(move |t| ci.lock().unwrap().push(t));
        let (cr, cw) = tokio::io::split(a);
        // Glance's own server asks for a VNC password: the client's warning is answered up front
        // (a remembered choice, which holds only for a Tailscale peer).
        crate::rfb::trust::ack_for_test("test:5900", crate::rfb::trust::Login::Vnc);
        let opts = ConnectOptions {
            host: "test".into(),
            port: 5900,
            username: String::new(),
            password: client_pw.into(),
            quality,
            trust: None,
            unverified: None,
            automatic: false,
            tailnet: true,
            resume: None,
        };
        let session = rfb::start_on(Box::new(cr), Box::new(cw), opts, sink, clip).await?;
        Ok(Rig { session, events, clips_in, input, canvas: Canvas::default(), seen: 0 })
    }

    fn pump(&mut self) {
        let evs = self.events.lock().unwrap();
        for e in &evs[self.seen..] {
            self.canvas.apply(e);
        }
        self.seen = evs.len();
    }

    /// Waits until the client's pixels are within `mean` (average per channel) of the screen's.
    async fn until_close(&mut self, screen: &Screen, mean: f64) {
        let mut last = f64::MAX;
        for _ in 0..200 {
            self.pump();
            let (w, h) = screen.size();
            let want = screen_pixels(screen);
            if (self.canvas.w, self.canvas.h) == (w as usize, h as usize) {
                let err: u64 = self
                    .canvas
                    .px
                    .iter()
                    .zip(&want)
                    .map(|(a, b)| (0..3).map(|s| ((a >> (s * 8)) & 255).abs_diff((b >> (s * 8)) & 255) as u64).sum::<u64>())
                    .sum();
                last = err as f64 / (want.len() * 3) as f64;
                if last <= mean {
                    return;
                }
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        panic!("client never came close: mean error {last}");
    }

    /// Waits until the client shows exactly what the screen has.
    async fn until_matches(&mut self, screen: &Screen) {
        for _ in 0..200 {
            self.pump();
            let (w, h) = screen.size();
            let want = screen_pixels(screen);
            if (self.canvas.w, self.canvas.h) == (w as usize, h as usize) && self.canvas.px == want {
                return;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        let (w, h) = screen.size();
        let want = screen_pixels(screen);
        let diff = self.canvas.px.iter().zip(&want).filter(|(a, b)| a != b).count();
        panic!("client never matched: client {}x{}, screen {w}x{h}, {diff} pixels differ", self.canvas.w, self.canvas.h);
    }
}

fn screen_pixels(screen: &Screen) -> Vec<u32> {
    let mut out = Vec::new();
    screen.update(|f| {
        out = f.px.clone();
        vec![]
    });
    out
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn full_frame_then_incremental_zrle() {
    let screen = Screen::new(200, 130);
    fill_screen(&screen, 0);
    let mut rig = Rig::connect(screen.clone(), None, "", Quality::Sharp).await.unwrap();
    rig.until_matches(&screen).await;

    // Change one area: only that comes back, and the client matches again.
    screen.update(|f| {
        let r = Rect::new(37, 20, 50, 33);
        let px: Vec<u32> = (0..50 * 33).map(|i| 0x00FF00 + i as u32).collect();
        f.write(&r, &px);
        vec![r]
    });
    rig.until_matches(&screen).await;

    // A second full change.
    fill_screen(&screen, 0x5A5A5A);
    rig.until_matches(&screen).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn balanced_quality_uses_tight_and_jpeg() {
    // The client prefers Tight with JPEG quality 8: the noisy area comes back lossy, so
    // compare closely rather than exactly.
    let screen = Screen::new(256, 128);
    fill_screen(&screen, 7);
    let mut rig = Rig::connect(screen.clone(), None, "", Quality::Balanced).await.unwrap();
    rig.until_close(&screen, 12.0).await;

    // Smooth quality: stronger JPEG, still recognisable.
    let mut rig = Rig::connect(screen.clone(), None, "", Quality::Smooth).await.unwrap();
    rig.until_close(&screen, 20.0).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn vnc_password() {
    let screen = Screen::new(32, 32);
    fill_screen(&screen, 1);
    let mut rig = Rig::connect(screen.clone(), Some("pa55"), "pa55", Quality::Sharp).await.unwrap();
    rig.until_matches(&screen).await;

    let err = Rig::connect(screen.clone(), Some("pa55"), "wrong", Quality::Sharp).await.err().expect("wrong password must fail");
    assert!(format!("{err:#}").contains("Wrong password"), "{err:#}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn input_and_clipboard() {
    let screen = Screen::new(64, 48);
    let mut rig = Rig::connect(screen.clone(), None, "", Quality::Sharp).await.unwrap();
    rig.until_matches(&screen).await;

    rig.session.send(Out::Key { down: true, keysym: 0x61 });
    rig.session.send(Out::Key { down: false, keysym: 0x61 });
    rig.session.send(Out::Pointer { mask: 1, x: 10, y: 20 });
    rig.session.send(Out::CutText("from viewer".into()));
    screen.send_clipboard("from host".into());

    for _ in 0..100 {
        if rig.input.clips.lock().unwrap().len() == 1 && rig.clips_in.lock().unwrap().len() == 1 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert_eq!(*rig.input.keys.lock().unwrap(), vec![(true, 0x61), (false, 0x61)]);
    assert_eq!(*rig.input.pointer.lock().unwrap(), vec![(1, 10, 20)]);
    assert_eq!(*rig.input.clips.lock().unwrap(), vec!["from viewer".to_string()]);
    assert_eq!(*rig.clips_in.lock().unwrap(), vec!["from host".to_string()]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn resize_and_cursor() {
    let screen = Screen::new(80, 60);
    fill_screen(&screen, 2);
    let mut rig = Rig::connect(screen.clone(), None, "", Quality::Sharp).await.unwrap();
    rig.until_matches(&screen).await;

    screen.resize(120, 40);
    fill_screen(&screen, 3);
    screen.set_cursor(Some(Cursor { hot_x: 2, hot_y: 3, w: 9, h: 5, rgba: vec![200; 9 * 5 * 4] }));
    rig.until_matches(&screen).await;
    for _ in 0..100 {
        rig.pump();
        if rig.canvas.cursor.is_some() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert_eq!(rig.canvas.cursor, Some((2, 3, 9, 5)));
}

/// A hand-written viewer that asks for 16-bit RGB565 big-endian pixels in Raw encoding,
/// the way old or minimal viewers do.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn raw_rgb565_viewer() {
    let screen = Screen::new(5, 3);
    screen.update(|f| {
        f.px = vec![0xFF0000, 0x00FF00, 0x0000FF, 0xFFFFFF, 0x000000, 0x808080, 0x123456, 0xABCDEF, 0x010203, 0xFEDCBA, 0x7F7F7F, 0x00FFFF, 0xFF00FF, 0xFFFF00, 0x111111];
        vec![f.bounds()]
    });
    let (mut c, s) = tokio::io::duplex(1 << 16);
    let scr = screen.clone();
    tokio::spawn(async move {
        let cfg = ServerConfig { name: "x".into(), password: None, view_only: false };
        let _ = serve(s, scr, Arc::new(Recorder::default()), cfg).await;
    });
    let mut ver = [0u8; 12];
    c.read_exact(&mut ver).await.unwrap();
    assert_eq!(&ver, b"RFB 003.008\n");
    c.write_all(b"RFB 003.008\n").await.unwrap();
    let mut types = [0u8; 2];
    c.read_exact(&mut types).await.unwrap();
    assert_eq!(types, [1, 1]);
    c.write_all(&[1]).await.unwrap();
    assert_eq!(c.read_u32().await.unwrap(), 0);
    c.write_all(&[1]).await.unwrap();
    let mut init = [0u8; 24];
    c.read_exact(&mut init).await.unwrap();
    assert_eq!(&init[..4], &[0, 5, 0, 3]);
    assert_eq!(PixelFormat::parse(init[4..20].try_into().unwrap()).unwrap(), PixelFormat::NATIVE);
    let mut name = vec![0u8; u32::from_be_bytes(init[20..24].try_into().unwrap()) as usize];
    c.read_exact(&mut name).await.unwrap();

    let rgb565 = PixelFormat { bpp: 16, depth: 16, big_endian: true, true_colour: true, r_max: 31, g_max: 63, b_max: 31, r_shift: 11, g_shift: 5, b_shift: 0 };
    let mut msg = vec![0, 0, 0, 0];
    msg.extend(rgb565.to_bytes());
    msg.extend([2, 0, 0, 1]);
    msg.extend(0i32.to_be_bytes());
    msg.extend([3, 0, 0, 0, 0, 0, 0, 5, 0, 3]);
    c.write_all(&msg).await.unwrap();

    let mut head = [0u8; 4 + 12];
    c.read_exact(&mut head).await.unwrap();
    assert_eq!(&head[..4], &[0, 0, 0, 1]);
    assert_eq!(&head[4..12], &[0, 0, 0, 0, 0, 5, 0, 3]);
    assert_eq!(i32::from_be_bytes(head[12..16].try_into().unwrap()), 0);
    let mut px = vec![0u8; 5 * 3 * 2];
    c.read_exact(&mut px).await.unwrap();
    let got: Vec<u16> = px.chunks_exact(2).map(|b| u16::from_be_bytes([b[0], b[1]])).collect();
    let want: Vec<u16> = screen_pixels(&screen).iter().map(|&p| rgb565.value(p) as u16).collect();
    assert_eq!(got, want);
    assert_eq!(got[0], 0xF800);
}
