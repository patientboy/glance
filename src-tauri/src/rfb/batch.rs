//! Binary events sent to the UI over a Tauri channel (all integers little-endian).
//!
//! Event = [type u8] + payload:
//!   INIT   : w u16, h u16, name utf8
//!   BATCH  : count u32, then `count` records: [kind u8][x u16][y u16][w u16][h u16] + payload
//!            PIXELS: w*h*4 RGBA · COPY: sx u16, sy u16 · FILL: RGBA · RESIZE: none
//!            CURSOR: x,y = hotspot, w*h*4 RGBA
//!            SCREENS: x = count, then count × (x u16, y u16, w u16, h u16)
//!   STATS  : fps u32, kbps u32
//!   BELL   : none
//!   CLOSED : retryable u8, kind u8 (`FailKind`), reason utf8

pub const EV_INIT: u8 = 1;
pub const EV_BATCH: u8 = 2;
pub const EV_STATS: u8 = 3;
pub const EV_BELL: u8 = 4;
pub const EV_CLOSED: u8 = 5;

pub const K_PIXELS: u8 = 0;
pub const K_COPY: u8 = 1;
pub const K_FILL: u8 = 2;
pub const K_RESIZE: u8 = 3;
pub const K_CURSOR: u8 = 4;
pub const K_SCREENS: u8 = 5;

pub struct Batch {
    buf: Vec<u8>,
    count: u32,
}

impl Batch {
    pub fn new() -> Self {
        let mut buf = Vec::with_capacity(1 << 16);
        buf.push(EV_BATCH);
        buf.extend_from_slice(&[0; 4]);
        Self { buf, count: 0 }
    }

    fn head(&mut self, kind: u8, x: u16, y: u16, w: u16, h: u16) {
        self.count += 1;
        self.buf.push(kind);
        for v in [x, y, w, h] {
            self.buf.extend_from_slice(&v.to_le_bytes());
        }
    }

    pub fn pixels(&mut self, x: u16, y: u16, w: u16, h: u16, rgba: &[u8]) {
        debug_assert_eq!(rgba.len(), w as usize * h as usize * 4);
        self.head(K_PIXELS, x, y, w, h);
        self.buf.extend_from_slice(rgba);
    }

    pub fn copy(&mut self, x: u16, y: u16, w: u16, h: u16, sx: u16, sy: u16) {
        self.head(K_COPY, x, y, w, h);
        self.buf.extend_from_slice(&sx.to_le_bytes());
        self.buf.extend_from_slice(&sy.to_le_bytes());
    }

    pub fn fill(&mut self, x: u16, y: u16, w: u16, h: u16, rgba: [u8; 4]) {
        self.head(K_FILL, x, y, w, h);
        self.buf.extend_from_slice(&rgba);
    }

    pub fn resize(&mut self, w: u16, h: u16) {
        self.head(K_RESIZE, 0, 0, w, h);
    }

    pub fn cursor(&mut self, hx: u16, hy: u16, w: u16, h: u16, rgba: &[u8]) {
        self.head(K_CURSOR, hx, hy, w, h);
        self.buf.extend_from_slice(rgba);
    }

    /// The remote machine's monitors, as rectangles in the framebuffer.
    pub fn screens(&mut self, screens: &[[u16; 4]]) {
        self.head(K_SCREENS, screens.len() as u16, 0, 0, 0);
        for s in screens {
            for v in s {
                self.buf.extend_from_slice(&v.to_le_bytes());
            }
        }
    }

    pub fn is_empty(&self) -> bool {
        self.count == 0
    }

    pub fn finish(mut self) -> Vec<u8> {
        self.buf[1..5].copy_from_slice(&self.count.to_le_bytes());
        self.buf
    }
}

pub fn init_event(w: u16, h: u16, name: &str) -> Vec<u8> {
    let mut v = vec![EV_INIT];
    v.extend_from_slice(&w.to_le_bytes());
    v.extend_from_slice(&h.to_le_bytes());
    v.extend_from_slice(name.as_bytes());
    v
}

/// `[5][retryable u8][kind u8][reason]`: the kind is decided in Rust (see `FailKind`).
pub fn closed_event(kind: super::FailKind, reason: &str) -> Vec<u8> {
    let mut v = vec![EV_CLOSED, kind.retryable() as u8, kind.byte()];
    v.extend_from_slice(reason.as_bytes());
    v
}

pub fn stats_event(fps: u32, kbps: u32) -> Vec<u8> {
    let mut v = vec![EV_STATS];
    v.extend_from_slice(&fps.to_le_bytes());
    v.extend_from_slice(&kbps.to_le_bytes());
    v
}
