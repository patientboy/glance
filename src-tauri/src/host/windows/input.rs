//! Viewer keys and pointer → Windows, with SendInput.
//!
//! Keys go as scancodes so games and remote tools see real keys; characters no key on the
//! current layout can type go as Unicode. Anything still held when the viewer leaves is released.

use std::collections::HashSet;
use std::sync::Mutex;

use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::{
    GetSystemMetrics, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN,
};

use crate::host::keys::{self, Key};
use crate::host::server::Input;

/// The shared monitor's position on the virtual desktop.
#[derive(Clone, Copy, Debug)]
pub struct Placement {
    pub x: i32,
    pub y: i32,
}

pub struct WinInput {
    place: Mutex<Placement>,
    state: Mutex<State>,
}

#[derive(Default)]
struct State {
    mask: u8,
    /// Scancodes (with the extended flag in bit 8) currently held down by the viewer.
    held: HashSet<u16>,
}

impl WinInput {
    pub fn new(place: Placement) -> Self {
        Self { place: Mutex::new(place), state: Mutex::new(State::default()) }
    }

    pub fn set_placement(&self, place: Placement) {
        *self.place.lock().unwrap() = place;
    }
}

fn send(inputs: &[INPUT]) {
    if !inputs.is_empty() {
        unsafe {
            SendInput(inputs, std::mem::size_of::<INPUT>() as i32);
        }
    }
}

fn mouse(dx: i32, dy: i32, data: i32, flags: MOUSE_EVENT_FLAGS) -> INPUT {
    INPUT {
        r#type: INPUT_MOUSE,
        Anonymous: INPUT_0 { mi: MOUSEINPUT { dx, dy, mouseData: data as u32, dwFlags: flags, time: 0, dwExtraInfo: 0 } },
    }
}

fn keyboard(vk: u16, scan: u16, flags: KEYBD_EVENT_FLAGS) -> INPUT {
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: VIRTUAL_KEY(vk), wScan: scan, dwFlags: flags, time: 0, dwExtraInfo: 0 } },
    }
}

/// A key as a scancode, with bit 8 set for extended keys (arrows, right Ctrl/Alt, …).
fn scancode(vk: u16) -> Option<u16> {
    let sc = unsafe { MapVirtualKeyW(vk as u32, MAPVK_VK_TO_VSC_EX) };
    if sc == 0 {
        return None;
    }
    let ext = (sc >> 8) & 0xff == 0xe0;
    Some((sc & 0xff) as u16 | if ext { 0x100 } else { 0 })
}

fn scan_input(sc: u16, down: bool) -> INPUT {
    let mut flags = KEYEVENTF_SCANCODE;
    if sc & 0x100 != 0 {
        flags |= KEYEVENTF_EXTENDEDKEY;
    }
    if !down {
        flags |= KEYEVENTF_KEYUP;
    }
    keyboard(0, sc & 0xff, flags)
}

impl Input for WinInput {
    fn key(&self, down: bool, keysym: u32) {
        let Some(key) = keys::from_keysym(keysym) else { return };
        let vk = match key {
            // Pause has no plain scancode: send the virtual key.
            Key::Vk(keys::vk::PAUSE) => {
                let flags = if down { KEYBD_EVENT_FLAGS(0) } else { KEYEVENTF_KEYUP };
                send(&[keyboard(keys::vk::PAUSE, 0, flags)]);
                return;
            }
            Key::Vk(v) => Some(v),
            Key::Char(c) => {
                let mut buf = [0u16; 2];
                let units = c.encode_utf16(&mut buf);
                // The key that types it (the viewer already sent any Shift it needs).
                let r = if units.len() == 1 { unsafe { VkKeyScanW(units[0]) } } else { -1 };
                if r == -1 {
                    // No key types it on this layout: send the character itself, on key down.
                    if down {
                        let mut ins = Vec::new();
                        for &u in units.iter() {
                            ins.push(keyboard(0, u, KEYEVENTF_UNICODE));
                            ins.push(keyboard(0, u, KEYEVENTF_UNICODE | KEYEVENTF_KEYUP));
                        }
                        send(&ins);
                    }
                    return;
                }
                Some((r as u16) & 0xff)
            }
        };
        let Some(sc) = vk.and_then(scancode) else { return };
        let mut st = self.state.lock().unwrap();
        if down {
            st.held.insert(sc);
        } else if !st.held.remove(&sc) {
            return; // never pressed through us
        }
        drop(st);
        send(&[scan_input(sc, down)]);
    }

    fn pointer(&self, mask: u8, x: u16, y: u16) {
        let place = *self.place.lock().unwrap();
        let (vx, vy, vw, vh) = unsafe {
            (
                GetSystemMetrics(SM_XVIRTUALSCREEN),
                GetSystemMetrics(SM_YVIRTUALSCREEN),
                GetSystemMetrics(SM_CXVIRTUALSCREEN).max(2),
                GetSystemMetrics(SM_CYVIRTUALSCREEN).max(2),
            )
        };
        // Absolute coordinates are 0..65535 across the whole virtual desktop.
        let px = place.x + x as i32 - vx;
        let py = place.y + y as i32 - vy;
        let dx = (px as i64 * 65535 / (vw as i64 - 1)) as i32;
        let dy = (py as i64 * 65535 / (vh as i64 - 1)) as i32;
        let mut ins = vec![mouse(dx, dy, 0, MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_VIRTUALDESK)];

        let mut st = self.state.lock().unwrap();
        let (old, new) = (st.mask, mask);
        st.mask = mask;
        drop(st);
        let changed = |bit: u8| (old ^ new) & bit != 0;
        let pressed = |bit: u8| new & bit != 0;
        for (bit, down, up) in [
            (1, MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP),
            (2, MOUSEEVENTF_MIDDLEDOWN, MOUSEEVENTF_MIDDLEUP),
            (4, MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP),
        ] {
            if changed(bit) {
                ins.push(mouse(0, 0, 0, if pressed(bit) { down } else { up }));
            }
        }
        // Buttons 4–7 are wheel steps: one notch each time they go down.
        for (bit, delta, flag) in [(8, 120, MOUSEEVENTF_WHEEL), (16, -120, MOUSEEVENTF_WHEEL), (32, -120, MOUSEEVENTF_HWHEEL), (64, 120, MOUSEEVENTF_HWHEEL)] {
            if changed(bit) && pressed(bit) {
                ins.push(mouse(0, 0, delta, flag));
            }
        }
        send(&ins);
    }

    fn clipboard(&self, text: String) {
        crate::host::clipboard::set(&text);
    }

    fn disconnected(&self) {
        let mut st = self.state.lock().unwrap();
        let held: Vec<u16> = st.held.drain().collect();
        let mask = std::mem::take(&mut st.mask);
        drop(st);
        let mut ins: Vec<INPUT> = held.into_iter().map(|sc| scan_input(sc, false)).collect();
        for (bit, up) in [(1, MOUSEEVENTF_LEFTUP), (2, MOUSEEVENTF_MIDDLEUP), (4, MOUSEEVENTF_RIGHTUP)] {
            if mask & bit != 0 {
                ins.push(mouse(0, 0, 0, up));
            }
        }
        send(&ins);
    }
}
