//! The host's clipboard while sharing: viewer text goes in, and changes made on this computer
//! go out to viewers. Polled, because that works the same on every desktop platform.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use super::fb::Screen;

/// The last text we know is on the clipboard, so we don't echo a viewer's text back to it.
fn last() -> &'static Mutex<String> {
    static LAST: OnceLock<Mutex<String>> = OnceLock::new();
    LAST.get_or_init(Mutex::default)
}

fn normalize(text: &str) -> String {
    text.replace("\r\n", "\n")
}

/// Puts a viewer's text on this computer's clipboard.
pub fn set(text: &str) {
    let text = normalize(text);
    *last().lock().unwrap() = text.clone();
    #[cfg(windows)]
    let text = text.replace('\n', "\r\n");
    if let Ok(mut cb) = arboard::Clipboard::new() {
        let _ = cb.set_text(text);
    }
}

/// Sends clipboard changes on this computer to the screen's viewers until `stop` is set.
pub fn watch(screen: Arc<Screen>, stop: Arc<AtomicBool>) -> std::thread::JoinHandle<()> {
    std::thread::spawn(move || {
        let mut cb = arboard::Clipboard::new().ok();
        // Whatever is there when sharing starts isn't sent.
        if let Some(t) = cb.as_mut().and_then(|c| c.get_text().ok()) {
            *last().lock().unwrap() = normalize(&t);
        }
        while !stop.load(Ordering::Relaxed) {
            std::thread::sleep(Duration::from_millis(500));
            if cb.is_none() {
                cb = arboard::Clipboard::new().ok();
            }
            let Some(text) = cb.as_mut().and_then(|c| c.get_text().ok()).map(|t| normalize(&t)) else { continue };
            let mut l = last().lock().unwrap();
            if text.is_empty() || *l == text {
                continue;
            }
            *l = text.clone();
            drop(l);
            if screen.viewer_count() > 0 {
                screen.send_clipboard(text);
            }
        }
    })
}
