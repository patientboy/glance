//! Windows: capture the screen and inject the viewer's input.

pub mod capture;
pub mod input;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

pub use capture::{monitors, Monitor};

use super::fb::Screen;

/// A running capture of one monitor: the screen viewers see and where their input goes.
pub struct Share {
    pub screen: Arc<Screen>,
    pub input: Arc<input::WinInput>,
    _capture: capture::Capture,
    clip_stop: Arc<AtomicBool>,
}

impl Share {
    pub fn start(monitor: usize) -> Share {
        let mons = monitors();
        let m = mons.get(monitor).or(mons.first()).cloned();
        let (w, h, place) = match &m {
            Some(m) => (m.w as u16, m.h as u16, input::Placement { x: m.x, y: m.y }),
            None => (1, 1, input::Placement { x: 0, y: 0 }),
        };
        let screen = Screen::new(w.max(1), h.max(1));
        let input = Arc::new(input::WinInput::new(place));
        let capture = capture::start(screen.clone(), monitor, input.clone());
        let clip_stop = Arc::new(AtomicBool::new(false));
        super::clipboard::watch(screen.clone(), clip_stop.clone());
        Share { screen, input, _capture: capture, clip_stop }
    }
}

impl Drop for Share {
    fn drop(&mut self) {
        self.clip_stop.store(true, Ordering::Relaxed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    /// Smoke test on a real Windows machine (CI runners have no interactive desktop, so
    /// capture may legitimately produce nothing there): starting and stopping must not hang
    /// or crash, and the screen keeps a sane size.
    #[test]
    fn start_and_stop() {
        let mons = monitors();
        assert!(!mons.is_empty());
        eprintln!("monitors: {mons:?}");
        let share = Share::start(0);
        std::thread::sleep(Duration::from_millis(1500));
        let (w, h) = share.screen.size();
        eprintln!("captured size: {w}x{h}");
        assert!(w > 0 && h > 0);
        drop(share);
    }
}
