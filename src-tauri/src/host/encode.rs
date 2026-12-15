//! Rectangle encoders: Raw and ZRLE. Each viewer has its own encoder state (ZRLE's zlib
//! stream lives for the whole connection).

use flate2::{Compress, Compression, FlushCompress};

use super::pixel::PixelFormat;

pub const RAW: i32 = 0;
pub const ZRLE: i32 = 16;

/// Raw: every pixel in the viewer's format.
pub fn raw(pf: &PixelFormat, px: &[u32], out: &mut Vec<u8>) {
    out.reserve(px.len() * pf.bytes_per_pixel());
    for &p in px {
        pf.put(pf.value(p), out);
    }
}

/// Runs a whole input through a persistent deflate stream with a sync flush, appending to `out`.
pub fn deflate(z: &mut Compress, input: &[u8], out: &mut Vec<u8>) {
    let mut pos = 0usize;
    loop {
        out.reserve(input.len() / 2 + 4096);
        let before = z.total_in();
        z.compress_vec(&input[pos..], out, FlushCompress::Sync).expect("deflate never fails on valid state");
        pos += (z.total_in() - before) as usize;
        // Done once all input is in and the flush didn't run out of room.
        if pos >= input.len() && out.len() < out.capacity() {
            break;
        }
    }
}

pub struct Zrle {
    z: Compress,
    tile: Vec<u32>,
    plain: Vec<u8>,
    zipped: Vec<u8>,
}

impl Zrle {
    pub fn new(level: u32) -> Self {
        Self { z: Compress::new(Compression::new(level.min(9)), true), tile: Vec::new(), plain: Vec::new(), zipped: Vec::new() }
    }

    /// Encodes a `w`×`h` rectangle (pixels 0x00RRGGBB) as ZRLE: u32 length + zlib data.
    pub fn encode(&mut self, pf: &PixelFormat, w: usize, h: usize, px: &[u32], out: &mut Vec<u8>) {
        let cp = pf.cpixel_len();
        self.plain.clear();
        for ty in (0..h).step_by(64) {
            for tx in (0..w).step_by(64) {
                let (tw, th) = ((w - tx).min(64), (h - ty).min(64));
                self.tile.clear();
                for y in ty..ty + th {
                    self.tile.extend(px[y * w + tx..y * w + tx + tw].iter().map(|&p| pf.value(p)));
                }
                tile(pf, cp, tw, th, &self.tile, &mut self.plain);
            }
        }
        self.zipped.clear();
        deflate(&mut self.z, &self.plain, &mut self.zipped);
        out.extend_from_slice(&(self.zipped.len() as u32).to_be_bytes());
        out.extend_from_slice(&self.zipped);
    }
}

/// Bytes needed for a run length in (palette) RLE: (len-1) as 255s plus a remainder byte.
fn len_bytes(len: usize) -> usize {
    (len - 1) / 255 + 1
}

fn put_len(len: usize, out: &mut Vec<u8>) {
    let mut n = len - 1;
    while n >= 255 {
        out.push(255);
        n -= 255;
    }
    out.push(n as u8);
}

/// One ZRLE tile, picking the smallest of raw, solid, packed palette, plain RLE and palette RLE.
fn tile(pf: &PixelFormat, cp: usize, w: usize, h: usize, t: &[u32], out: &mut Vec<u8>) {
    let n = t.len();
    // Palette (up to 127 colours) and runs.
    let mut pal: Vec<u32> = Vec::with_capacity(16);
    let mut runs: Vec<(u32, usize)> = Vec::new();
    for &p in t {
        match runs.last_mut() {
            Some((c, l)) if *c == p => *l += 1,
            _ => runs.push((p, 1)),
        }
        if pal.len() <= 127 && !pal.contains(&p) {
            pal.push(p);
        }
    }
    if pal.len() == 1 {
        out.push(1);
        pf.put_cpixel(pal[0], cp, out);
        return;
    }
    let raw_cost = n * cp;
    let rle_cost: usize = runs.iter().map(|&(_, l)| cp + len_bytes(l)).sum();
    let mut best = (raw_cost, 0u8);
    if rle_cost < best.0 {
        best = (rle_cost, 128);
    }
    if pal.len() <= 127 {
        let pal_rle: usize = pal.len() * cp + runs.iter().map(|&(_, l)| if l == 1 { 1 } else { 1 + len_bytes(l) }).sum::<usize>();
        if pal_rle < best.0 {
            best = (pal_rle, 128 + pal.len() as u8);
        }
        if pal.len() <= 16 {
            let bits = bits_for(pal.len());
            let packed = pal.len() * cp + (w * bits).div_ceil(8) * h;
            if packed < best.0 {
                best = (packed, pal.len() as u8);
            }
        }
    }
    let index = |c: u32| pal.iter().position(|&p| p == c).unwrap() as u8;
    let sub = best.1;
    out.push(sub);
    match sub {
        0 => t.iter().for_each(|&p| pf.put_cpixel(p, cp, out)),
        128 => {
            for &(c, l) in &runs {
                pf.put_cpixel(c, cp, out);
                put_len(l, out);
            }
        }
        2..=16 => {
            pal.iter().for_each(|&p| pf.put_cpixel(p, cp, out));
            let bits = bits_for(pal.len());
            for row in t.chunks_exact(w) {
                let (mut byte, mut used) = (0u8, 0usize);
                for &p in row {
                    byte |= index(p) << (8 - bits - used);
                    used += bits;
                    if used == 8 {
                        out.push(byte);
                        (byte, used) = (0, 0);
                    }
                }
                if used > 0 {
                    out.push(byte);
                }
            }
        }
        _ => {
            pal.iter().for_each(|&p| pf.put_cpixel(p, cp, out));
            for &(c, l) in &runs {
                if l == 1 {
                    out.push(index(c));
                } else {
                    out.push(index(c) | 128);
                    put_len(l, out);
                }
            }
        }
    }
}

fn bits_for(colours: usize) -> usize {
    match colours {
        0..=2 => 1,
        3..=4 => 2,
        _ => 4,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rfb::decode::zrle as unzrle;

    /// Glance's client format, which the client's ZRLE decoder expects.
    const GLANCE: PixelFormat = PixelFormat { r_shift: 0, g_shift: 8, b_shift: 16, ..PixelFormat::NATIVE };

    fn rgba(px: &[u32]) -> Vec<u8> {
        px.iter().flat_map(|&p| [(p >> 16) as u8, (p >> 8) as u8, p as u8, 255]).collect()
    }

    fn roundtrip(w: usize, h: usize, px: &[u32]) {
        let mut enc = Zrle::new(6);
        let mut dec = flate2::Decompress::new(true);
        let mut scratch = Vec::new();
        // Twice, so the persistent zlib stream is exercised across rectangles.
        for _ in 0..2 {
            let mut out = Vec::new();
            enc.encode(&GLANCE, w, h, px, &mut out);
            let len = u32::from_be_bytes(out[..4].try_into().unwrap()) as usize;
            assert_eq!(len, out.len() - 4);
            let img = unzrle(&mut dec, &mut scratch, &out[4..], w, h).unwrap();
            assert_eq!(img, rgba(px));
        }
    }

    #[test]
    fn zrle_every_subencoding() {
        // Solid, two colours (packed), a few colours in long runs (palette RLE), noise (raw),
        // spread over several tiles including partial ones.
        let (w, h) = (150, 70);
        let px: Vec<u32> = (0..w * h)
            .map(|i| {
                let (x, y) = (i % w, i / w);
                match x / 40 {
                    0 => 0x336699,
                    1 => if (x + y) % 2 == 0 { 0xFFFFFF } else { 0x000000 },
                    2 => [0xFF0000, 0x00FF00, 0x0000FF, 0x808080][(y / 7) % 4],
                    _ => ((i as u32).wrapping_mul(2654435761) >> 8) & 0xFF_FFFF,
                }
            })
            .collect();
        roundtrip(w, h, &px);
    }

    #[test]
    fn zrle_small_and_long_runs() {
        roundtrip(1, 1, &[0x123456]);
        roundtrip(300, 3, &vec![0xABCDEF; 900]); // runs longer than 255
        let px: Vec<u32> = (0..64 * 64).map(|i| if i % 600 < 300 { 0x10 } else { 0x20 }).collect();
        roundtrip(64, 64, &px);
    }
}
