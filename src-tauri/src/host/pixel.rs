//! RFB pixel formats: converting our 0x00RRGGBB pixels to whatever format a viewer asked for.

use anyhow::{bail, Result};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PixelFormat {
    pub bpp: u8,
    pub depth: u8,
    pub big_endian: bool,
    pub true_colour: bool,
    pub r_max: u16,
    pub g_max: u16,
    pub b_max: u16,
    pub r_shift: u8,
    pub g_shift: u8,
    pub b_shift: u8,
}

impl PixelFormat {
    /// What we announce in ServerInit: 32 bpp, little-endian, 0x00RRGGBB (B G R X in memory).
    pub const NATIVE: Self = Self {
        bpp: 32,
        depth: 24,
        big_endian: false,
        true_colour: true,
        r_max: 255,
        g_max: 255,
        b_max: 255,
        r_shift: 16,
        g_shift: 8,
        b_shift: 0,
    };

    pub fn parse(b: &[u8; 16]) -> Result<Self> {
        let pf = Self {
            bpp: b[0],
            depth: b[1],
            big_endian: b[2] != 0,
            true_colour: b[3] != 0,
            r_max: u16::from_be_bytes([b[4], b[5]]),
            g_max: u16::from_be_bytes([b[6], b[7]]),
            b_max: u16::from_be_bytes([b[8], b[9]]),
            r_shift: b[10],
            g_shift: b[11],
            b_shift: b[12],
        };
        if !pf.true_colour {
            bail!("Colour-map pixel formats aren't supported");
        }
        if !matches!(pf.bpp, 8 | 16 | 32) {
            bail!("Unsupported pixel size: {} bits", pf.bpp);
        }
        if pf.r_shift > 31 || pf.g_shift > 31 || pf.b_shift > 31 {
            bail!("Invalid pixel format");
        }
        Ok(pf)
    }

    pub fn to_bytes(&self) -> [u8; 16] {
        let [r0, r1] = self.r_max.to_be_bytes();
        let [g0, g1] = self.g_max.to_be_bytes();
        let [b0, b1] = self.b_max.to_be_bytes();
        [
            self.bpp,
            self.depth,
            self.big_endian as u8,
            self.true_colour as u8,
            r0,
            r1,
            g0,
            g1,
            b0,
            b1,
            self.r_shift,
            self.g_shift,
            self.b_shift,
            0,
            0,
            0,
        ]
    }

    pub fn bytes_per_pixel(&self) -> usize {
        self.bpp as usize / 8
    }

    /// The pixel value for an 0x00RRGGBB colour.
    #[inline]
    pub fn value(&self, rgb: u32) -> u32 {
        if *self == Self::NATIVE {
            return rgb;
        }
        let scale = |c: u32, max: u16| if max == 255 { c } else { (c * max as u32 + 127) / 255 };
        let r = scale((rgb >> 16) & 255, self.r_max);
        let g = scale((rgb >> 8) & 255, self.g_max);
        let b = scale(rgb & 255, self.b_max);
        (r << self.r_shift) | (g << self.g_shift) | (b << self.b_shift)
    }

    /// Appends a pixel value in the viewer's byte order.
    #[inline]
    pub fn put(&self, v: u32, out: &mut Vec<u8>) {
        let n = self.bytes_per_pixel();
        if self.big_endian {
            out.extend_from_slice(&v.to_be_bytes()[4 - n..]);
        } else {
            out.extend_from_slice(&v.to_le_bytes()[..n]);
        }
    }

    /// ZRLE's compact pixel: 3 bytes when a 32-bit pixel's colours all fit in 24 bits.
    pub fn cpixel_len(&self) -> usize {
        let top = (self.r_max as u64) << self.r_shift | (self.g_max as u64) << self.g_shift | (self.b_max as u64) << self.b_shift;
        if self.bpp == 32 && self.depth <= 24 && top <= 0xFF_FFFF {
            3
        } else {
            self.bytes_per_pixel()
        }
    }

    /// Appends a ZRLE compact pixel (the value's least significant bytes, in byte order).
    #[inline]
    pub fn put_cpixel(&self, v: u32, cp: usize, out: &mut Vec<u8>) {
        if cp == 3 {
            if self.big_endian {
                out.extend_from_slice(&v.to_be_bytes()[1..]);
            } else {
                out.extend_from_slice(&v.to_le_bytes()[..3]);
            }
        } else {
            self.put(v, out);
        }
    }

    /// Tight sends 24-bit R, G, B pixels for formats like this.
    pub fn tight_rgb(&self) -> bool {
        self.bpp == 32 && self.depth == 24 && self.r_max == 255 && self.g_max == 255 && self.b_max == 255
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_and_bytes() {
        let rgb565 = PixelFormat {
            bpp: 16,
            depth: 16,
            big_endian: true,
            true_colour: true,
            r_max: 31,
            g_max: 63,
            b_max: 31,
            r_shift: 11,
            g_shift: 5,
            b_shift: 0,
        };
        assert_eq!(rgb565.value(0xFF0000), 0xF800);
        assert_eq!(rgb565.value(0x00FF00), 0x07E0);
        let mut out = Vec::new();
        rgb565.put(0xF800, &mut out);
        assert_eq!(out, [0xF8, 0x00]);
        assert_eq!(rgb565.cpixel_len(), 2);

        // Glance's own client: R G B X in memory.
        let glance = PixelFormat { r_shift: 0, g_shift: 8, b_shift: 16, ..PixelFormat::NATIVE };
        let mut out = Vec::new();
        let v = glance.value(0x112233);
        glance.put(v, &mut out);
        assert_eq!(out, [0x11, 0x22, 0x33, 0]);
        out.clear();
        glance.put_cpixel(v, glance.cpixel_len(), &mut out);
        assert_eq!(out, [0x11, 0x22, 0x33]);
        assert!(glance.tight_rgb());
        assert_eq!(PixelFormat::parse(&glance.to_bytes()).unwrap(), glance);
    }
}
