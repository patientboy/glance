//! The shared screen: the latest captured frame, what changed since each viewer's last update,
//! the cursor shape, and clipboard text going out. Capture writes into it; every connected
//! viewer reads from it at its own pace.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use tokio::sync::Notify;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rect {
    pub x: u16,
    pub y: u16,
    pub w: u16,
    pub h: u16,
}

impl Rect {
    pub const fn new(x: u16, y: u16, w: u16, h: u16) -> Self {
        Self { x, y, w, h }
    }
    pub fn is_empty(&self) -> bool {
        self.w == 0 || self.h == 0
    }
    pub fn right(&self) -> u32 {
        self.x as u32 + self.w as u32
    }
    pub fn bottom(&self) -> u32 {
        self.y as u32 + self.h as u32
    }
    pub fn area(&self) -> u64 {
        self.w as u64 * self.h as u64
    }
    pub fn contains(&self, o: &Rect) -> bool {
        o.x >= self.x && o.y >= self.y && o.right() <= self.right() && o.bottom() <= self.bottom()
    }
    pub fn intersect(&self, o: &Rect) -> Option<Rect> {
        let x0 = self.x.max(o.x) as u32;
        let y0 = self.y.max(o.y) as u32;
        let x1 = self.right().min(o.right());
        let y1 = self.bottom().min(o.bottom());
        (x1 > x0 && y1 > y0).then(|| Rect::new(x0 as u16, y0 as u16, (x1 - x0) as u16, (y1 - y0) as u16))
    }
    pub fn union(&self, o: &Rect) -> Rect {
        let x0 = self.x.min(o.x) as u32;
        let y0 = self.y.min(o.y) as u32;
        let x1 = self.right().max(o.right());
        let y1 = self.bottom().max(o.bottom());
        Rect::new(x0 as u16, y0 as u16, (x1 - x0) as u16, (y1 - y0) as u16)
    }
}

/// Changed areas. Kept small: overlapping rectangles merge when that doesn't add much area,
/// and past a few dozen they collapse into their bounding box.
#[derive(Default, Clone, Debug)]
pub struct Region {
    rects: Vec<Rect>,
}

impl Region {
    const MAX: usize = 48;

    pub fn add(&mut self, r: Rect) {
        if r.is_empty() || self.rects.iter().any(|e| e.contains(&r)) {
            return;
        }
        let mut r = r;
        // Merge with neighbours when the union wastes little.
        loop {
            let pos = self.rects.iter().position(|e| {
                let u = e.union(&r);
                e.intersect(&r).is_some() && u.area() <= (e.area() + r.area()) * 5 / 4
            });
            match pos {
                Some(i) => r = self.rects.swap_remove(i).union(&r),
                None => break,
            }
        }
        self.rects.retain(|e| !r.contains(e));
        self.rects.push(r);
        if self.rects.len() > Self::MAX {
            let b = self.rects.iter().skip(1).fold(self.rects[0], |a, e| a.union(e));
            self.rects = vec![b];
        }
    }

    pub fn is_empty(&self) -> bool {
        self.rects.is_empty()
    }

    pub fn intersects(&self, r: &Rect) -> bool {
        self.rects.iter().any(|e| e.intersect(r).is_some())
    }

    /// Removes and returns the parts inside `within`. Parts outside it are dropped: viewers
    /// ask for the whole screen in practice.
    pub fn take(&mut self, within: &Rect) -> Vec<Rect> {
        std::mem::take(&mut self.rects).iter().filter_map(|r| r.intersect(within)).collect()
    }

    pub fn clear(&mut self) {
        self.rects.clear();
    }
}

/// A captured frame: pixels as 0x00RRGGBB, row-major.
#[derive(Clone)]
pub struct Frame {
    pub w: u16,
    pub h: u16,
    pub px: Vec<u32>,
}

impl Frame {
    pub fn new(w: u16, h: u16) -> Self {
        Self { w, h, px: vec![0; w as usize * h as usize] }
    }
    pub fn bounds(&self) -> Rect {
        Rect::new(0, 0, self.w, self.h)
    }
    /// Copies a rectangle out (row-major, `r.w * r.h` pixels). `r` must be inside the frame.
    pub fn read(&self, r: &Rect) -> Vec<u32> {
        let mut out = Vec::with_capacity(r.w as usize * r.h as usize);
        for y in r.y as usize..r.bottom() as usize {
            let row = y * self.w as usize;
            out.extend_from_slice(&self.px[row + r.x as usize..row + r.right() as usize]);
        }
        out
    }
    /// Copies a captured 32-bit BGRA image (rows `pitch` bytes apart, same size as the frame)
    /// in, comparing 64×64 tiles, and returns the tiles that changed.
    pub fn blit_bgra(&mut self, src: &[u8], pitch: usize) -> Vec<Rect> {
        const T: usize = 64;
        let (w, h) = (self.w as usize, self.h as usize);
        let mut changed = Vec::new();
        for ty in (0..h).step_by(T) {
            for tx in (0..w).step_by(T) {
                let (tw, th) = ((w - tx).min(T), (h - ty).min(T));
                let mut dirty = false;
                for y in ty..ty + th {
                    let row = &src[y * pitch + tx * 4..y * pitch + (tx + tw) * 4];
                    let dst = &mut self.px[y * w + tx..y * w + tx + tw];
                    for (d, p) in dst.iter_mut().zip(row.chunks_exact(4)) {
                        let v = u32::from_le_bytes([p[0], p[1], p[2], 0]);
                        if *d != v {
                            *d = v;
                            dirty = true;
                        }
                    }
                }
                if dirty {
                    changed.push(Rect::new(tx as u16, ty as u16, tw as u16, th as u16));
                }
            }
        }
        changed
    }

    /// Writes a rectangle of pixels (row-major) into the frame.
    pub fn write(&mut self, r: &Rect, px: &[u32]) {
        let w = r.w as usize;
        for (i, y) in (r.y as usize..r.bottom() as usize).enumerate() {
            let row = y * self.w as usize + r.x as usize;
            self.px[row..row + w].copy_from_slice(&px[i * w..(i + 1) * w]);
        }
    }
}

/// Cursor shape: hotspot and RGBA pixels (alpha 0 = transparent).
#[derive(Clone, Debug, PartialEq)]
pub struct Cursor {
    pub hot_x: u16,
    pub hot_y: u16,
    pub w: u16,
    pub h: u16,
    pub rgba: Vec<u8>,
}

#[derive(Default)]
struct Viewer {
    damage: Region,
    resized: bool,
    cursor_changed: bool,
    clip: Option<String>,
}

struct Inner {
    frame: Frame,
    cursor: Option<Cursor>,
    viewers: HashMap<u64, Viewer>,
    next_id: u64,
}

pub struct Screen {
    inner: Mutex<Inner>,
    changed: Notify,
}

/// What a viewer should be sent next.
#[derive(Default)]
pub struct Pending {
    pub size: (u16, u16),
    pub resized: bool,
    pub cursor: Option<Cursor>,
    /// Changed rectangles with their pixels, copied out so encoding doesn't hold the lock.
    pub rects: Vec<(Rect, Vec<u32>)>,
}

impl Pending {
    pub fn is_empty(&self) -> bool {
        !self.resized && self.cursor.is_none() && self.rects.is_empty()
    }
}

impl Screen {
    pub fn new(w: u16, h: u16) -> Arc<Self> {
        Arc::new(Self {
            inner: Mutex::new(Inner { frame: Frame::new(w, h), cursor: None, viewers: HashMap::new(), next_id: 1 }),
            changed: Notify::new(),
        })
    }

    pub fn size(&self) -> (u16, u16) {
        let i = self.inner.lock().unwrap();
        (i.frame.w, i.frame.h)
    }

    pub fn viewer_count(&self) -> usize {
        self.inner.lock().unwrap().viewers.len()
    }

    /// Changes the frame. `f` returns the rectangles it changed.
    pub fn update(&self, f: impl FnOnce(&mut Frame) -> Vec<Rect>) {
        let mut i = self.inner.lock().unwrap();
        let bounds = i.frame.bounds();
        let rects = f(&mut i.frame);
        for v in i.viewers.values_mut() {
            for r in rects.iter().filter_map(|r| r.intersect(&bounds)) {
                v.damage.add(r);
            }
        }
        drop(i);
        self.changed.notify_waiters();
    }

    /// A new screen size: the frame starts black and every viewer gets all of it again.
    pub fn resize(&self, w: u16, h: u16) {
        let mut i = self.inner.lock().unwrap();
        if (i.frame.w, i.frame.h) == (w, h) {
            return;
        }
        i.frame = Frame::new(w, h);
        let full = i.frame.bounds();
        for v in i.viewers.values_mut() {
            v.resized = true;
            v.damage.clear();
            v.damage.add(full);
        }
        drop(i);
        self.changed.notify_waiters();
    }

    pub fn set_cursor(&self, c: Option<Cursor>) {
        let mut i = self.inner.lock().unwrap();
        if i.cursor == c {
            return;
        }
        i.cursor = c;
        for v in i.viewers.values_mut() {
            v.cursor_changed = true;
        }
        drop(i);
        self.changed.notify_waiters();
    }

    /// Clipboard text for every viewer (the host's clipboard changed).
    pub fn send_clipboard(&self, text: String) {
        let mut i = self.inner.lock().unwrap();
        for v in i.viewers.values_mut() {
            v.clip = Some(text.clone());
        }
        drop(i);
        self.changed.notify_waiters();
    }

    /// Registers a viewer; it starts with the whole screen to send.
    pub fn join(self: &Arc<Self>) -> ViewerHandle {
        let mut i = self.inner.lock().unwrap();
        let id = i.next_id;
        i.next_id += 1;
        let mut v = Viewer { cursor_changed: i.cursor.is_some(), ..Default::default() };
        v.damage.add(i.frame.bounds());
        i.viewers.insert(id, v);
        ViewerHandle { screen: self.clone(), id }
    }
}

/// One viewer's view of the screen. Leaving (drop) unregisters it.
pub struct ViewerHandle {
    screen: Arc<Screen>,
    id: u64,
}

impl ViewerHandle {
    fn with<T>(&self, f: impl FnOnce(&mut Inner, u64) -> T) -> T {
        let mut i = self.screen.inner.lock().unwrap();
        f(&mut i, self.id)
    }

    /// Marks a rectangle as needing to be sent again (a non-incremental request).
    pub fn mark(&self, r: Rect) {
        self.with(|i, id| {
            let b = i.frame.bounds();
            if let (Some(r), Some(v)) = (r.intersect(&b), i.viewers.get_mut(&id)) {
                v.damage.add(r);
            }
        });
    }

    /// Anything to send for a request covering `within` (or clipboard text)?
    pub fn has_pending(&self, within: &Rect) -> bool {
        self.with(|i, id| {
            i.viewers
                .get(&id)
                .is_some_and(|v| v.resized || v.cursor_changed || v.clip.is_some() || v.damage.intersects(within))
        })
    }

    /// Waits until there is something to send.
    pub async fn wait(&self, within: &Rect) {
        loop {
            let n = self.screen.changed.notified();
            tokio::pin!(n);
            n.as_mut().enable();
            if self.has_pending(within) {
                return;
            }
            n.await;
        }
    }

    pub fn take_clipboard(&self) -> Option<String> {
        self.with(|i, id| i.viewers.get_mut(&id).and_then(|v| v.clip.take()))
    }

    /// Takes what changed inside `within`, with its pixels.
    pub fn take(&self, within: &Rect) -> Pending {
        self.with(|i, id| {
            let Inner { frame, cursor, viewers, .. } = i;
            let Some(v) = viewers.get_mut(&id) else { return Pending::default() };
            let mut p = Pending { size: (frame.w, frame.h), resized: std::mem::take(&mut v.resized), ..Default::default() };
            if std::mem::take(&mut v.cursor_changed) {
                p.cursor = cursor.clone();
            }
            // After a resize the viewer's request still has the old size: send the whole frame.
            let within = if p.resized { frame.bounds() } else { *within };
            p.rects = v.damage.take(&within).into_iter().map(|r| (r, frame.read(&r))).collect();
            p
        })
    }
}

impl Drop for ViewerHandle {
    fn drop(&mut self) {
        self.with(|i, id| i.viewers.remove(&id));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn region_merges_and_clips() {
        let mut r = Region::default();
        r.add(Rect::new(0, 0, 10, 10));
        r.add(Rect::new(2, 2, 3, 3)); // inside: ignored
        r.add(Rect::new(5, 0, 10, 10)); // overlapping: merged
        let got = r.take(&Rect::new(0, 0, 12, 100));
        assert_eq!(got, vec![Rect::new(0, 0, 12, 10)]);
        assert!(r.is_empty());
    }

    #[test]
    fn region_collapses_when_large() {
        let mut r = Region::default();
        // 49 separate rectangles: one more than the limit, so they collapse.
        for i in 0..49u16 {
            r.add(Rect::new(i * 3, i * 3, 1, 1));
        }
        assert_eq!(r.take(&Rect::new(0, 0, 1000, 1000)), vec![Rect::new(0, 0, 145, 145)]);
    }

    #[test]
    fn blit_finds_changed_tiles() {
        let (w, h) = (130usize, 70usize);
        let pitch = w * 4 + 8; // padded rows, as GPUs return them
        let mut src = vec![0u8; pitch * h];
        let mut f = Frame::new(w as u16, h as u16);
        assert!(f.blit_bgra(&src, pitch).is_empty());
        // One pixel in the second tile row, third column: B=1 G=2 R=3.
        let (x, y) = (129, 65);
        src[y * pitch + x * 4..y * pitch + x * 4 + 4].copy_from_slice(&[1, 2, 3, 255]);
        assert_eq!(f.blit_bgra(&src, pitch), vec![Rect::new(128, 64, 2, 6)]);
        assert_eq!(f.px[y * w + x], 0x030201);
        assert!(f.blit_bgra(&src, pitch).is_empty());
    }

    #[test]
    fn frame_read_write() {
        let mut f = Frame::new(4, 3);
        f.write(&Rect::new(1, 1, 2, 2), &[1, 2, 3, 4]);
        assert_eq!(f.read(&Rect::new(0, 1, 4, 1)), vec![0, 1, 2, 0]);
        assert_eq!(f.read(&Rect::new(1, 2, 2, 1)), vec![3, 4]);
    }
}
