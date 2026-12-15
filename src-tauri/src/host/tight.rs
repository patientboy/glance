//! Tight encoding: solid fills, palettes (two colours at 1 bit per pixel), full colour through
//! zlib, and JPEG for photo-like areas when the viewer allows lossy quality. Only for viewers
//! using 24-bit colour (`PixelFormat::tight_rgb`), which is what Tight's 3-byte pixels need.

use flate2::{Compress, Compression};

use super::encode::deflate;
use super::fb::Rect;

pub const TIGHT: i32 = 7;
/// Tight subrectangles: at most this wide, and at most this many pixels.
const MAX_W: usize = 2048;
const MAX_PIXELS: usize = 65536;
/// Streams, as TightVNC uses them: full colour, two colours, indexed.
const FULL: usize = 0;
const MONO: usize = 1;
const INDEXED: usize = 2;

pub struct Tight {
    streams: [Compress; 4],
    level: u32,
    /// Stream-reset bits for the next rectangle (after a compression level change).
    reset: u8,
}

impl Tight {
    pub fn new(level: u32) -> Self {
        let level = level.min(9);
        Self { streams: std::array::from_fn(|_| Compress::new(Compression::new(level), true)), level, reset: 0 }
    }

    /// A new compression level: fresh zlib streams, and the viewer is told to reset its own.
    pub fn set_level(&mut self, level: u32) {
        let level = level.min(9);
        if level != self.level {
            *self = Self::new(level);
            self.reset = 0x0F;
        }
    }

    /// Encodes a rectangle (pixels 0x00RRGGBB) into one or more Tight subrectangles, each with
    /// its payload. `jpeg` is the JPEG quality (1–100) when the viewer accepts lossy updates.
    pub fn encode(&mut self, r: Rect, px: &[u32], jpeg: Option<u8>) -> Vec<(Rect, Vec<u8>)> {
        let (w, h) = (r.w as usize, r.h as usize);
        // With JPEG allowed, small tiles let text stay sharp next to photos; otherwise big
        // subrectangles compress better.
        let (sw, sh) = if jpeg.is_some() {
            (w.min(64), 64)
        } else {
            let sw = w.min(MAX_W);
            (sw, (MAX_PIXELS / sw).max(1))
        };
        let mut out = Vec::new();
        for y0 in (0..h).step_by(sh) {
            for x0 in (0..w).step_by(sw) {
                let (cw, ch) = ((w - x0).min(sw), (h - y0).min(sh));
                let mut sub = Vec::with_capacity(cw * ch);
                for y in y0..y0 + ch {
                    sub.extend_from_slice(&px[y * w + x0..y * w + x0 + cw]);
                }
                let rect = Rect::new(r.x + x0 as u16, r.y + y0 as u16, cw as u16, ch as u16);
                let mut data = Vec::new();
                self.subrect(cw, ch, &sub, jpeg, &mut data);
                data[0] |= std::mem::take(&mut self.reset);
                out.push((rect, data));
            }
        }
        out
    }

    fn subrect(&mut self, w: usize, h: usize, px: &[u32], jpeg: Option<u8>, out: &mut Vec<u8>) {
        // Up to 256 distinct colours; more means "many".
        let mut pal: Vec<u32> = Vec::with_capacity(16);
        for &p in px {
            if !pal.contains(&p) {
                pal.push(p);
                if pal.len() > 256 {
                    break;
                }
            }
        }
        let rgb = |p: u32| [(p >> 16) as u8, (p >> 8) as u8, p as u8];

        if pal.len() == 1 {
            out.push(0x80); // fill
            out.extend(rgb(pal[0]));
            return;
        }
        if let Some(q) = jpeg {
            if pal.len() > 64 && w * h >= 1024 {
                let data: Vec<u8> = px.iter().flat_map(|&p| rgb(p)).collect();
                let mut jpg = Vec::new();
                let enc = jpeg_encoder::Encoder::new(&mut jpg, q);
                if enc.encode(&data, w as u16, h as u16, jpeg_encoder::ColorType::Rgb).is_ok() {
                    out.push(0x90); // JPEG
                    compact_len(jpg.len(), out);
                    out.extend(jpg);
                    return;
                }
            }
        }
        if pal.len() <= 256 && (pal.len() <= 16 || pal.len() * 4 < w * h) {
            // Palette filter.
            let stream = if pal.len() == 2 { MONO } else { INDEXED };
            out.push(((stream as u8) | 0x04) << 4);
            out.push(1); // filter id: palette
            out.push((pal.len() - 1) as u8);
            for &p in &pal {
                out.extend(rgb(p));
            }
            let index = |c: u32| pal.iter().position(|&p| p == c).unwrap() as u8;
            let data: Vec<u8> = if pal.len() == 2 {
                let mut d = Vec::with_capacity(w.div_ceil(8) * h);
                for row in px.chunks_exact(w) {
                    for chunk in row.chunks(8) {
                        let mut b = 0u8;
                        for (i, &p) in chunk.iter().enumerate() {
                            b |= index(p) << (7 - i);
                        }
                        d.push(b);
                    }
                }
                d
            } else {
                px.iter().map(|&p| index(p)).collect()
            };
            self.data(stream, &data, out);
            return;
        }
        // Full colour, no filter.
        out.push((FULL as u8) << 4);
        let data: Vec<u8> = px.iter().flat_map(|&p| rgb(p)).collect();
        self.data(FULL, &data, out);
    }

    /// Pixel data: sent as is when under 12 bytes, otherwise zlib with a compact length.
    fn data(&mut self, stream: usize, data: &[u8], out: &mut Vec<u8>) {
        if data.len() < 12 {
            out.extend_from_slice(data);
            return;
        }
        let mut z = Vec::new();
        deflate(&mut self.streams[stream], data, &mut z);
        compact_len(z.len(), out);
        out.extend(z);
    }

    pub fn level(&self) -> u32 {
        self.level
    }
}

/// Tight's 1–3 byte length.
fn compact_len(n: usize, out: &mut Vec<u8>) {
    let mut n = n;
    out.push((n & 0x7f) as u8 | if n > 0x7f { 0x80 } else { 0 });
    if n > 0x7f {
        n >>= 7;
        out.push((n & 0x7f) as u8 | if n > 0x7f { 0x80 } else { 0 });
        if n > 0x7f {
            out.push((n >> 7) as u8);
        }
    }
}

/// JPEG quality for Tight's quality levels 0–9 (TightVNC's table).
pub fn jpeg_quality(level: i32) -> u8 {
    [15, 29, 41, 42, 62, 77, 79, 86, 92, 100][level.clamp(0, 9) as usize]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rfb::batch::{Batch, K_FILL, K_PIXELS};
    use crate::rfb::decode::Decoders;
    use crate::rfb::io::Rd;

    /// Decodes our output with Glance's own Tight decoder and returns the RGB pixels.
    async fn decode(dec: &mut Decoders, rect: Rect, data: &[u8]) -> Vec<u32> {
        let mut rd = Rd::new(data);
        let mut batch = Batch::new();
        crate::rfb::tight(&mut rd, dec, &mut batch, rect.x, rect.y, rect.w, rect.h).await.unwrap();
        let ev = batch.finish();
        let n = rect.w as usize * rect.h as usize;
        match ev[5] {
            K_PIXELS => ev[14..14 + n * 4].chunks_exact(4).map(|p| (p[0] as u32) << 16 | (p[1] as u32) << 8 | p[2] as u32).collect(),
            K_FILL => vec![(ev[14] as u32) << 16 | (ev[15] as u32) << 8 | ev[16] as u32; n],
            k => panic!("unexpected record {k}"),
        }
    }

    async fn roundtrip(w: u16, h: u16, px: &[u32], jpeg: Option<u8>) -> Vec<u32> {
        let mut t = Tight::new(6);
        let mut dec = Decoders::new();
        let mut got = vec![0u32; w as usize * h as usize];
        // Twice: the zlib streams carry over between rectangles.
        for _ in 0..2 {
            for (r, data) in t.encode(Rect::new(0, 0, w, h), px, jpeg) {
                let sub = decode(&mut dec, r, &data).await;
                for (i, p) in sub.into_iter().enumerate() {
                    got[(r.y as usize + i / r.w as usize) * w as usize + r.x as usize + i % r.w as usize] = p;
                }
            }
        }
        got
    }

    #[tokio::test]
    async fn lossless_paths() {
        // fill
        assert_eq!(roundtrip(10, 10, &[0x123456; 100], None).await, vec![0x123456; 100]);
        // two colours (1 bit per pixel, odd width)
        let mono: Vec<u32> = (0..13 * 7).map(|i| if i % 3 == 0 { 0xFFFFFF } else { 0x000000 }).collect();
        assert_eq!(roundtrip(13, 7, &mono, None).await, mono);
        // indexed
        let idx: Vec<u32> = (0..40 * 20).map(|i| [0xFF0000, 0x00FF00, 0x0000FF, 0x777777, 0x123123][i % 5]).collect();
        assert_eq!(roundtrip(40, 20, &idx, None).await, idx);
        // full colour
        let full: Vec<u32> = (0..50 * 30u32).map(|i| i.wrapping_mul(2654435761) >> 8 & 0xFF_FFFF).collect();
        assert_eq!(roundtrip(50, 30, &full, None).await, full);
        // tiny (data under 12 bytes goes uncompressed)
        assert_eq!(roundtrip(2, 1, &[0x010203, 0x040506], None).await, vec![0x010203, 0x040506]);
    }

    #[tokio::test]
    async fn splits_wide_and_large_rects() {
        let (w, h) = (2100u16, 40u16);
        let px: Vec<u32> = (0..w as u32 * h as u32).map(|i| (i % 97) * 0x010101).collect();
        assert_eq!(roundtrip(w, h, &px, None).await, px);
    }

    #[tokio::test]
    async fn jpeg_for_photos() {
        let (w, h) = (64u16, 48u16);
        // A smooth gradient: many colours, which JPEG handles well.
        let px: Vec<u32> = (0..w as u32 * h as u32).map(|i| ((i % 64) * 4) << 16 | ((i / 64) * 5) << 8 | 0x40).collect();
        let mut t = Tight::new(6);
        let parts = t.encode(Rect::new(0, 0, w, h), &px, Some(90));
        assert_eq!(parts[0].1[0], 0x90, "expected JPEG");
        let got = roundtrip(w, h, &px, Some(90)).await;
        let err: u64 = got
            .iter()
            .zip(&px)
            .map(|(a, b)| (0..3).map(|s| ((a >> (s * 8)) & 255).abs_diff((b >> (s * 8)) & 255) as u64).sum::<u64>())
            .sum();
        let mean = err as f64 / (px.len() * 3) as f64;
        assert!(mean < 4.0, "mean error {mean}");
    }

    #[test]
    fn compact_lengths() {
        for (n, want) in [(5usize, vec![5u8]), (200, vec![0xC8, 0x01]), (20000, vec![0xA0, 0x9C, 0x01])] {
            let mut out = Vec::new();
            compact_len(n, &mut out);
            assert_eq!(out, want, "{n}");
        }
    }
}
