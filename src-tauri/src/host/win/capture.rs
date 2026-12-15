//! Screen capture on Windows: DXGI Desktop Duplication, with a GDI fallback where it isn't
//! available (some VMs, Remote Desktop sessions, old drivers). Runs on its own thread and
//! writes into the shared `Screen`; only tiles that really changed are marked.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use anyhow::{anyhow, bail, Context, Result};
use windows::core::Interface;
use windows::Win32::Foundation::HMODULE;
use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_UNKNOWN;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::Common::DXGI_SAMPLE_DESC;
use windows::Win32::Graphics::Dxgi::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_CXSCREEN, SM_CYSCREEN};

use super::input::{Placement, WinInput};
use crate::host::fb::{Cursor, Screen};

#[derive(Clone, Debug, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Monitor {
    pub index: usize,
    pub name: String,
    pub x: i32,
    pub y: i32,
    pub w: u32,
    pub h: u32,
    pub primary: bool,
}

/// Monitors attached to the desktop, in DXGI order.
pub fn monitors() -> Vec<Monitor> {
    let mut out = Vec::new();
    let _ = for_each_output(|_, _, desc| {
        let r = desc.DesktopCoordinates;
        let name = String::from_utf16_lossy(&desc.DeviceName).trim_end_matches('\0').to_string();
        out.push(Monitor {
            index: out.len(),
            name,
            x: r.left,
            y: r.top,
            w: (r.right - r.left) as u32,
            h: (r.bottom - r.top) as u32,
            primary: r.left == 0 && r.top == 0,
        });
        false
    });
    if out.is_empty() {
        let (w, h) = unsafe { (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN)) };
        out.push(Monitor { index: 0, name: "Screen".into(), x: 0, y: 0, w: w.max(1) as u32, h: h.max(1) as u32, primary: true });
    }
    out
}

/// Calls `f` for each output attached to the desktop until it returns true.
fn for_each_output(mut f: impl FnMut(&IDXGIAdapter1, &IDXGIOutput, &DXGI_OUTPUT_DESC) -> bool) -> Result<()> {
    unsafe {
        let factory: IDXGIFactory1 = CreateDXGIFactory1()?;
        let mut a = 0;
        while let Ok(adapter) = factory.EnumAdapters1(a) {
            let mut o = 0;
            while let Ok(output) = adapter.EnumOutputs(o) {
                let desc = output.GetDesc()?;
                if desc.AttachedToDesktop.as_bool() && f(&adapter, &output, &desc) {
                    return Ok(());
                }
                o += 1;
            }
            a += 1;
        }
    }
    Ok(())
}

/// The capture thread; told to stop when dropped. It isn't joined: dropping happens on async
/// tasks, and the thread notices within about 100 ms on its own.
pub struct Capture {
    stop: Arc<AtomicBool>,
    _thread: Option<JoinHandle<()>>,
}

impl Drop for Capture {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

/// Sleeps up to `dur`, waking early when told to stop.
fn nap(stop: &AtomicBool, dur: Duration) {
    let end = Instant::now() + dur;
    while !stop.load(Ordering::Relaxed) && Instant::now() < end {
        std::thread::sleep(Duration::from_millis(100).min(end - Instant::now()));
    }
}

pub fn start(screen: Arc<Screen>, monitor: usize, input: Arc<WinInput>) -> Capture {
    let stop = Arc::new(AtomicBool::new(false));
    let s = stop.clone();
    let thread = std::thread::Builder::new()
        .name("glance-capture".into())
        .spawn(move || run(&screen, monitor, &input, &s))
        .ok();
    Capture { stop, _thread: thread }
}

fn run(screen: &Screen, monitor: usize, input: &WinInput, stop: &AtomicBool) {
    while !stop.load(Ordering::Relaxed) {
        // Desktop Duplication until it fails for good; then GDI for a while before trying again
        // (it comes back after a full-screen app exits, a desktop switch, a driver update…).
        match Dda::new(monitor) {
            Ok(mut d) => {
                input.set_placement(d.place);
                loop {
                    if stop.load(Ordering::Relaxed) {
                        return;
                    }
                    match d.frame(screen) {
                        Ok(()) => {}
                        Err(e) => {
                            log::warn(&format!("Desktop Duplication stopped: {e:#}"));
                            break;
                        }
                    }
                }
                nap(stop, Duration::from_millis(200));
            }
            Err(e) => {
                log::warn(&format!("Desktop Duplication unavailable, using GDI: {e:#}"));
                gdi_for(screen, monitor, input, stop, Duration::from_secs(10));
            }
        }
    }
}

mod log {
    pub fn warn(msg: &str) {
        eprintln!("[glance share] {msg}");
    }
}

// ───────────── Desktop Duplication ─────────────

struct Dda {
    dev: ID3D11Device,
    ctx: ID3D11DeviceContext,
    dup: IDXGIOutputDuplication,
    staging: Option<(ID3D11Texture2D, u32, u32)>,
    place: Placement,
    shape: Vec<u8>,
}

impl Dda {
    fn new(monitor: usize) -> Result<Self> {
        let mut n = 0usize;
        let mut found = None;
        for_each_output(|adapter, output, desc| {
            if n == monitor {
                found = Some((adapter.clone(), output.clone(), desc.clone()));
                return true;
            }
            n += 1;
            false
        })?;
        let (adapter, output, desc) = found.ok_or_else(|| anyhow!("No monitor {monitor}"))?;
        let output1: IDXGIOutput1 = output.cast()?;
        let mut dev = None;
        let mut ctx = None;
        unsafe {
            D3D11CreateDevice(
                &adapter,
                D3D_DRIVER_TYPE_UNKNOWN,
                HMODULE::default(),
                D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                None,
                D3D11_SDK_VERSION,
                Some(&mut dev),
                None,
                Some(&mut ctx),
            )
            .context("D3D11CreateDevice")?;
        }
        let dev = dev.context("no D3D device")?;
        let ctx = ctx.context("no D3D context")?;
        let dup = unsafe { output1.DuplicateOutput(&dev) }.context("DuplicateOutput")?;
        let r = desc.DesktopCoordinates;
        Ok(Self { dev, ctx, dup, staging: None, place: Placement { x: r.left, y: r.top }, shape: Vec::new() })
    }

    /// Waits up to 100 ms for a new frame and copies what changed into the screen.
    fn frame(&mut self, screen: &Screen) -> Result<()> {
        let mut info = DXGI_OUTDUPL_FRAME_INFO::default();
        let mut res: Option<IDXGIResource> = None;
        if let Err(e) = unsafe { self.dup.AcquireNextFrame(100, &mut info, &mut res) } {
            if e.code() == DXGI_ERROR_WAIT_TIMEOUT {
                return Ok(());
            }
            bail!(e);
        }
        let result = self.process(screen, &info, res);
        unsafe {
            let _ = self.dup.ReleaseFrame();
        }
        result
    }

    fn process(&mut self, screen: &Screen, info: &DXGI_OUTDUPL_FRAME_INFO, res: Option<IDXGIResource>) -> Result<()> {
        if info.PointerShapeBufferSize > 0 {
            self.pointer_shape(screen, info.PointerShapeBufferSize);
        }
        // Only the pointer moved: nothing to copy.
        if info.LastPresentTime == 0 {
            return Ok(());
        }
        let tex: ID3D11Texture2D = res.context("no frame")?.cast()?;
        let mut desc = D3D11_TEXTURE2D_DESC::default();
        unsafe { tex.GetDesc(&mut desc) };
        let (w, h) = (desc.Width, desc.Height);
        if self.staging.as_ref().is_none_or(|(_, sw, sh)| (*sw, *sh) != (w, h)) {
            let sd = D3D11_TEXTURE2D_DESC {
                Width: w,
                Height: h,
                MipLevels: 1,
                ArraySize: 1,
                Format: desc.Format,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                Usage: D3D11_USAGE_STAGING,
                BindFlags: 0,
                CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
                MiscFlags: 0,
            };
            let mut t = None;
            unsafe { self.dev.CreateTexture2D(&sd, None, Some(&mut t)) }.context("CreateTexture2D")?;
            self.staging = Some((t.context("no staging texture")?, w, h));
        }
        let staging = &self.staging.as_ref().unwrap().0;
        screen.resize(w as u16, h as u16);
        unsafe {
            self.ctx.CopyResource(staging, &tex);
            let mut map = D3D11_MAPPED_SUBRESOURCE::default();
            self.ctx.Map(staging, 0, D3D11_MAP_READ, 0, Some(&mut map)).context("Map")?;
            let pitch = map.RowPitch as usize;
            let data = std::slice::from_raw_parts(map.pData as *const u8, pitch * h as usize);
            screen.update(|f| f.blit_bgra(data, pitch));
            self.ctx.Unmap(staging, 0);
        }
        Ok(())
    }

    fn pointer_shape(&mut self, screen: &Screen, size: u32) {
        self.shape.resize(size as usize, 0);
        let mut needed = 0u32;
        let mut si = DXGI_OUTDUPL_POINTER_SHAPE_INFO::default();
        let ok = unsafe {
            self.dup.GetFramePointerShape(size, self.shape.as_mut_ptr() as *mut _, &mut needed, &mut si)
        };
        if ok.is_err() {
            return;
        }
        if let Some(c) = cursor_from_shape(&self.shape, &si) {
            screen.set_cursor(Some(c));
        }
    }
}

/// Converts a Desktop Duplication pointer shape to RGBA.
fn cursor_from_shape(buf: &[u8], si: &DXGI_OUTDUPL_POINTER_SHAPE_INFO) -> Option<Cursor> {
    let (w, pitch) = (si.Width as usize, si.Pitch as usize);
    let hot = (si.HotSpot.x.max(0) as u16, si.HotSpot.y.max(0) as u16);
    let t = si.Type as i32;
    if t == DXGI_OUTDUPL_POINTER_SHAPE_TYPE_MONOCHROME.0 {
        // AND mask on top, XOR mask below, 1 bit per pixel.
        let h = si.Height as usize / 2;
        let bit = |row: usize, x: usize| buf.get(row * pitch + x / 8).is_some_and(|b| b & (0x80 >> (x % 8)) != 0);
        let mut rgba = Vec::with_capacity(w * h * 4);
        for y in 0..h {
            for x in 0..w {
                let (and, xor) = (bit(y, x), bit(y + h, x));
                rgba.extend(match (and, xor) {
                    (true, false) => [0, 0, 0, 0],       // transparent
                    (false, false) => [0, 0, 0, 255],    // black
                    (false, true) => [255, 255, 255, 255], // white
                    (true, true) => [0, 0, 0, 255],      // inverted: shown black
                });
            }
        }
        return Some(Cursor { hot_x: hot.0, hot_y: hot.1, w: w as u16, h: h as u16, rgba });
    }
    let h = si.Height as usize;
    let masked = t == DXGI_OUTDUPL_POINTER_SHAPE_TYPE_MASKED_COLOR.0;
    if t != DXGI_OUTDUPL_POINTER_SHAPE_TYPE_COLOR.0 && !masked {
        return None;
    }
    let mut rgba = Vec::with_capacity(w * h * 4);
    for y in 0..h {
        for x in 0..w {
            let p = buf.get(y * pitch + x * 4..y * pitch + x * 4 + 4)?;
            let (b, g, r, a) = (p[0], p[1], p[2], p[3]);
            let a = if masked {
                // 0x00 = opaque colour, 0xFF = XOR with the screen (shown where it isn't black).
                if a == 0 || (r | g | b) != 0 { 255 } else { 0 }
            } else {
                a
            };
            rgba.extend([r, g, b, a]);
        }
    }
    Some(Cursor { hot_x: hot.0, hot_y: hot.1, w: w as u16, h: h as u16, rgba })
}

// ───────────── GDI fallback ─────────────

struct Gdi {
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    screen_dc: HDC,
    mem_dc: HDC,
    bmp: HBITMAP,
    old: HGDIOBJ,
    bits: *mut std::ffi::c_void,
}

impl Gdi {
    fn new(m: &Monitor) -> Result<Self> {
        let (w, h) = (m.w as i32, m.h as i32);
        unsafe {
            let screen_dc = GetDC(None);
            let mem_dc = CreateCompatibleDC(Some(screen_dc));
            let bmi = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: w,
                    biHeight: -h, // top-down
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..Default::default()
                },
                ..Default::default()
            };
            let mut bits = std::ptr::null_mut();
            let bmp = match CreateDIBSection(Some(screen_dc), &bmi, DIB_RGB_COLORS, &mut bits, None, 0) {
                Ok(b) => b,
                Err(e) => {
                    let _ = DeleteDC(mem_dc);
                    ReleaseDC(None, screen_dc);
                    bail!("CreateDIBSection: {e}");
                }
            };
            let old = SelectObject(mem_dc, HGDIOBJ(bmp.0));
            Ok(Self { x: m.x, y: m.y, w, h, screen_dc, mem_dc, bmp, old, bits })
        }
    }

    fn grab(&self) -> Result<&[u8]> {
        unsafe {
            BitBlt(self.mem_dc, 0, 0, self.w, self.h, Some(self.screen_dc), self.x, self.y, SRCCOPY | CAPTUREBLT)?;
            Ok(std::slice::from_raw_parts(self.bits as *const u8, (self.w * self.h * 4) as usize))
        }
    }
}

impl Drop for Gdi {
    fn drop(&mut self) {
        unsafe {
            SelectObject(self.mem_dc, self.old);
            let _ = DeleteObject(HGDIOBJ(self.bmp.0));
            let _ = DeleteDC(self.mem_dc);
            ReleaseDC(None, self.screen_dc);
        }
    }
}

/// Captures with GDI every 100 ms for `dur` (or until stopped).
fn gdi_for(screen: &Screen, monitor: usize, input: &WinInput, stop: &AtomicBool, dur: Duration) {
    let mons = monitors();
    let m = mons.get(monitor).or(mons.first()).cloned();
    let Some(m) = m else { return nap(stop, dur) };
    input.set_placement(Placement { x: m.x, y: m.y });
    let gdi = match Gdi::new(&m) {
        Ok(g) => g,
        Err(e) => {
            log::warn(&format!("GDI capture unavailable: {e:#}"));
            return nap(stop, dur);
        }
    };
    screen.resize(m.w as u16, m.h as u16);
    let end = Instant::now() + dur;
    while Instant::now() < end && !stop.load(Ordering::Relaxed) {
        if let Ok(data) = gdi.grab() {
            screen.update(|f| f.blit_bgra(data, m.w as usize * 4));
        }
        nap(stop, Duration::from_millis(100));
    }
}
