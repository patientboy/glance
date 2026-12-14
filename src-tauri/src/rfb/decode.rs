//! Synchronous pixel decoders. Everything outputs tightly packed RGBA.

use anyhow::{anyhow, bail, Result};
use flate2::{Decompress, FlushDecompress};

/// Persistent zlib streams: one for ZRLE, four for Tight (they live for the whole connection).
pub struct Decoders {
    pub zrle: Decompress,
    pub zrle_out: Vec<u8>,
    pub tight: [Decompress; 4],
}

impl Decoders {
    pub fn new() -> Self {
        Self {
            zrle: Decompress::new(true),
            zrle_out: Vec::new(),
            tight: std::array::from_fn(|_| Decompress::new(true)),
        }
    }
}

/// Feed all of `input` through a persistent zlib stream, appending output to `out`.
pub fn inflate(z: &mut Decompress, input: &[u8], out: &mut Vec<u8>) -> Result<()> {
    let mut pos = 0usize;
    loop {
        if out.capacity() - out.len() < 32 * 1024 {
            out.reserve(256 * 1024);
        }
        let (in0, out0) = (z.total_in(), z.total_out());
        z.decompress_vec(&input[pos..], out, FlushDecompress::Sync)
            .map_err(|e| anyhow!("zlib error: {e}"))?;
        pos += (z.total_in() - in0) as usize;
        let progressed = z.total_in() != in0 || z.total_out() != out0;
        let out_full = out.len() == out.capacity();
        if (pos >= input.len() && !out_full) || !progressed {
            return Ok(());
        }
    }
}

struct Cur<'a> {
    b: &'a [u8],
    p: usize,
}

impl Cur<'_> {
    fn u8(&mut self) -> Result<u8> {
        let v = *self.b.get(self.p).ok_or_else(|| anyhow!("ZRLE data truncated"))?;
        self.p += 1;
        Ok(v)
    }

    /// CPIXEL: 3 bytes (R G B) for our 32bpp depth-24 format.
    fn cpix(&mut self) -> Result<[u8; 4]> {
        let s = self.b.get(self.p..self.p + 3).ok_or_else(|| anyhow!("ZRLE data truncated"))?;
        self.p += 3;
        Ok([s[0], s[1], s[2], 255])
    }

    fn run(&mut self) -> Result<usize> {
        let mut n = 1usize;
        loop {
            let b = self.u8()?;
            n += b as usize;
            if b != 255 {
                return Ok(n);
            }
        }
    }

    fn palette(&mut self, n: usize) -> Result<Vec<[u8; 4]>> {
        (0..n).map(|_| self.cpix()).collect()
    }
}

/// ZRLE: zlib-compressed stream of 64×64 tiles, each raw / solid / packed-palette / RLE.
pub fn zrle(z: &mut Decompress, scratch: &mut Vec<u8>, data: &[u8], w: usize, h: usize) -> Result<Vec<u8>> {
    scratch.clear();
    inflate(z, data, scratch)?;
    let mut c = Cur { b: scratch, p: 0 };
    let mut img = vec![0u8; w * h * 4];

    let mut ty = 0;
    while ty < h {
        let th = (h - ty).min(64);
        let mut tx = 0;
        while tx < w {
            let tw = (w - tx).min(64);
            let n = tw * th;
            let mut set = |i: usize, px: [u8; 4]| {
                let o = ((ty + i / tw) * w + tx + i % tw) * 4;
                img[o..o + 4].copy_from_slice(&px);
            };
            let sub = c.u8()?;
            match sub {
                0 => {
                    for i in 0..n {
                        let p = c.cpix()?;
                        set(i, p);
                    }
                }
                1 => {
                    let p = c.cpix()?;
                    for i in 0..n {
                        set(i, p);
                    }
                }
                2..=16 => {
                    let pal = c.palette(sub as usize)?;
                    let bits: u8 = match sub {
                        2 => 1,
                        3 | 4 => 2,
                        _ => 4,
                    };
                    let mask = (1u8 << bits) - 1;
                    for y in 0..th {
                        let (mut byte, mut left) = (0u8, 0u8);
                        for x in 0..tw {
                            if left == 0 {
                                byte = c.u8()?;
                                left = 8;
                            }
                            left -= bits;
                            let idx = ((byte >> left) & mask) as usize;
                            let p = *pal.get(idx).ok_or_else(|| anyhow!("ZRLE palette index out of range"))?;
                            set(y * tw + x, p);
                        }
                    }
                }
                128 => {
                    let mut i = 0;
                    while i < n {
                        let p = c.cpix()?;
                        let r = c.run()?;
                        for _ in 0..r.min(n - i) {
                            set(i, p);
                            i += 1;
                        }
                    }
                }
                130..=255 => {
                    let pal = c.palette((sub - 128) as usize)?;
                    let mut i = 0;
                    while i < n {
                        let b = c.u8()?;
                        let p = *pal.get((b & 127) as usize).ok_or_else(|| anyhow!("ZRLE palette index out of range"))?;
                        let r = if b & 128 != 0 { c.run()? } else { 1 };
                        for _ in 0..r.min(n - i) {
                            set(i, p);
                            i += 1;
                        }
                    }
                }
                _ => bail!("Invalid ZRLE subencoding {sub}"),
            }
            tx += 64;
        }
        ty += 64;
    }
    Ok(img)
}

pub fn rgb_to_rgba(rgb: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(rgb.len() / 3 * 4);
    for p in rgb.chunks_exact(3) {
        out.extend_from_slice(&[p[0], p[1], p[2], 255]);
    }
    out
}

/// Tight palette filter. Two colours pack 1 bit per pixel (rows byte-padded), otherwise 1 byte.
pub fn tight_palette(pal: &[[u8; 4]], data: &[u8], w: usize, h: usize) -> Result<Vec<u8>> {
    let mut out = Vec::with_capacity(w * h * 4);
    if pal.len() == 2 {
        let row = (w + 7) / 8;
        for y in 0..h {
            for x in 0..w {
                let byte = *data.get(y * row + x / 8).ok_or_else(|| anyhow!("Tight data truncated"))?;
                let bit = (byte >> (7 - (x % 8))) & 1;
                out.extend_from_slice(&pal[bit as usize]);
            }
        }
    } else {
        for &i in data.iter().take(w * h) {
            out.extend_from_slice(pal.get(i as usize).ok_or_else(|| anyhow!("Tight palette index out of range"))?);
        }
    }
    if out.len() != w * h * 4 {
        bail!("Tight data truncated");
    }
    Ok(out)
}

/// Tight gradient filter: each component is predicted from left + up − up-left.
pub fn tight_gradient(d: &[u8], w: usize, h: usize) -> Result<Vec<u8>> {
    if d.len() < w * h * 3 {
        bail!("Tight data truncated");
    }
    let mut out = vec![255u8; w * h * 4];
    for y in 0..h {
        for x in 0..w {
            for c in 0..3 {
                let left = if x > 0 { out[(y * w + x - 1) * 4 + c] as i32 } else { 0 };
                let up = if y > 0 { out[((y - 1) * w + x) * 4 + c] as i32 } else { 0 };
                let ul = if x > 0 && y > 0 { out[((y - 1) * w + x - 1) * 4 + c] as i32 } else { 0 };
                let pred = (left + up - ul).clamp(0, 255);
                out[(y * w + x) * 4 + c] = (pred + d[(y * w + x) * 3 + c] as i32) as u8;
            }
        }
    }
    Ok(out)
}

/// Decode a Tight JPEG rect, cropping/padding to the rect size if the server's JPEG differs.
pub fn jpeg(data: &[u8], w: usize, h: usize) -> Result<Vec<u8>> {
    use jpeg_decoder::{Decoder, PixelFormat};
    let mut d = Decoder::new(data);
    let px = d.decode().map_err(|e| anyhow!("JPEG error: {e}"))?;
    let info = d.info().ok_or_else(|| anyhow!("JPEG missing header"))?;
    let (jw, jh) = (info.width as usize, info.height as usize);
    let bpp = match info.pixel_format {
        PixelFormat::RGB24 => 3,
        PixelFormat::L8 => 1,
        other => bail!("Unsupported JPEG pixel format {other:?}"),
    };
    let mut out = vec![0u8; w * h * 4];
    for y in 0..h.min(jh) {
        for x in 0..w.min(jw) {
            let s = (y * jw + x) * bpp;
            let o = (y * w + x) * 4;
            if bpp == 3 {
                out[o..o + 3].copy_from_slice(&px[s..s + 3]);
            } else {
                out[o..o + 3].fill(px[s]);
            }
            out[o + 3] = 255;
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use flate2::{Compress, Compression, FlushCompress};

    fn deflate(z: &mut Compress, raw: &[u8]) -> Vec<u8> {
        let mut out = Vec::with_capacity(raw.len() + 1024);
        z.compress_vec(raw, &mut out, FlushCompress::Sync).unwrap();
        out
    }

    #[test]
    fn zrle_solid_palette_and_rle_tiles_across_two_rects() {
        let mut enc = Compress::new(Compression::default(), true);
        let mut dec = Decoders::new();

        // Rect 1: 70×2 → two tiles: a 64×2 solid red, then a 6×2 packed 2-colour palette.
        let mut raw = vec![1, 255, 0, 0];
        raw.extend([2, 0, 0, 255, 0, 255, 0]); // palette: blue, green
        raw.extend([0b1010_1000, 0b0101_0100]); // row0: G B G B G B, row1: B G B G B G
        let data = deflate(&mut enc, &raw);
        let img = zrle(&mut dec.zrle, &mut dec.zrle_out, &data, 70, 2).unwrap();
        assert_eq!(&img[0..4], &[255, 0, 0, 255]);
        let px = |x: usize, y: usize| &img[(y * 70 + x) * 4..(y * 70 + x) * 4 + 4];
        assert_eq!(px(64, 0), &[0, 255, 0, 255]);
        assert_eq!(px(65, 0), &[0, 0, 255, 255]);
        assert_eq!(px(64, 1), &[0, 0, 255, 255]);

        // Rect 2 on the same stream: 4×1 plain RLE, 3 white then 1 black.
        let raw = vec![128, 255, 255, 255, 2, 0, 0, 0, 0];
        let data = deflate(&mut enc, &raw);
        let img = zrle(&mut dec.zrle, &mut dec.zrle_out, &data, 4, 1).unwrap();
        assert_eq!(img, vec![255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 0, 0, 0, 255]);
    }

    #[test]
    fn gradient_reconstructs_flat_colour() {
        // Flat colour (10,20,30): first pixel carries it, the rest predict perfectly (0 residual).
        let mut d = vec![0u8; 2 * 2 * 3];
        d[..3].copy_from_slice(&[10, 20, 30]);
        let out = tight_gradient(&d, 2, 2).unwrap();
        for p in out.chunks_exact(4) {
            assert_eq!(p, &[10, 20, 30, 255]);
        }
    }
}
