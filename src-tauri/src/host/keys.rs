//! X11 keysyms (what RFB key events carry) → keys on this computer. Platform-independent: the
//! Windows input code turns `Key::Vk` into scancodes and `Key::Char` into the key that types it.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    /// A Windows virtual-key code for a non-character key.
    Vk(u16),
    /// A character: typed with whatever key produces it on the current layout.
    Char(char),
}

/// Windows virtual-key codes used below.
pub mod vk {
    pub const BACK: u16 = 0x08;
    pub const TAB: u16 = 0x09;
    pub const CLEAR: u16 = 0x0C;
    pub const RETURN: u16 = 0x0D;
    pub const PAUSE: u16 = 0x13;
    pub const CAPITAL: u16 = 0x14;
    pub const ESCAPE: u16 = 0x1B;
    pub const PRIOR: u16 = 0x21;
    pub const NEXT: u16 = 0x22;
    pub const END: u16 = 0x23;
    pub const HOME: u16 = 0x24;
    pub const LEFT: u16 = 0x25;
    pub const UP: u16 = 0x26;
    pub const RIGHT: u16 = 0x27;
    pub const DOWN: u16 = 0x28;
    pub const SNAPSHOT: u16 = 0x2C;
    pub const INSERT: u16 = 0x2D;
    pub const DELETE: u16 = 0x2E;
    pub const LWIN: u16 = 0x5B;
    pub const RWIN: u16 = 0x5C;
    pub const APPS: u16 = 0x5D;
    pub const NUMPAD0: u16 = 0x60;
    pub const MULTIPLY: u16 = 0x6A;
    pub const ADD: u16 = 0x6B;
    pub const SEPARATOR: u16 = 0x6C;
    pub const SUBTRACT: u16 = 0x6D;
    pub const DECIMAL: u16 = 0x6E;
    pub const DIVIDE: u16 = 0x6F;
    pub const F1: u16 = 0x70;
    pub const NUMLOCK: u16 = 0x90;
    pub const SCROLL: u16 = 0x91;
    pub const LSHIFT: u16 = 0xA0;
    pub const RSHIFT: u16 = 0xA1;
    pub const LCONTROL: u16 = 0xA2;
    pub const RCONTROL: u16 = 0xA3;
    pub const LMENU: u16 = 0xA4;
    pub const RMENU: u16 = 0xA5;
}

pub fn from_keysym(ks: u32) -> Option<Key> {
    use vk::*;
    let v = match ks {
        0xff08 => BACK,
        0xff09 | 0xfe20 => TAB, // Tab, ISO_Left_Tab (Shift+Tab)
        0xff0b => CLEAR,
        0xff0d => RETURN,
        0xff13 => PAUSE,
        0xff14 => SCROLL,
        0xff1b => ESCAPE,
        0xff50 => HOME,
        0xff51 => LEFT,
        0xff52 => UP,
        0xff53 => RIGHT,
        0xff54 => DOWN,
        0xff55 => PRIOR,
        0xff56 => NEXT,
        0xff57 => END,
        0xff61 => SNAPSHOT,
        0xff63 => INSERT,
        0xff67 => APPS,
        0xff7f => NUMLOCK,
        0xff8d => RETURN, // KP_Enter
        0xff95 => HOME,   // KP_Home … KP_Delete (Num Lock off)
        0xff96 => LEFT,
        0xff97 => UP,
        0xff98 => RIGHT,
        0xff99 => DOWN,
        0xff9a => PRIOR,
        0xff9b => NEXT,
        0xff9c => END,
        0xff9e => INSERT,
        0xff9f => DELETE,
        0xffaa => MULTIPLY,
        0xffab => ADD,
        0xffac => SEPARATOR,
        0xffad => SUBTRACT,
        0xffae => DECIMAL,
        0xffaf => DIVIDE,
        0xffb0..=0xffb9 => NUMPAD0 + (ks - 0xffb0) as u16,
        0xffbe..=0xffd5 => F1 + (ks - 0xffbe) as u16, // F1–F24
        0xffe1 => LSHIFT,
        0xffe2 => RSHIFT,
        0xffe3 => LCONTROL,
        0xffe4 => RCONTROL,
        0xffe5 => CAPITAL,
        0xffe7 | 0xffeb => LWIN, // Meta_L, Super_L
        0xffe8 | 0xffec => RWIN,
        0xffe9 => LMENU,
        0xffea | 0xfe03 => RMENU, // Alt_R, ISO_Level3_Shift (AltGr)
        0xffff => DELETE,
        // Latin-1 keysyms are their own code points; 0x01000000 + U is Unicode U.
        0x20..=0x7e | 0xa0..=0xff => return char::from_u32(ks).map(Key::Char),
        0x0100_0000..=0x0110_ffff => return char::from_u32(ks - 0x0100_0000).map(Key::Char),
        _ => return None,
    };
    Some(Key::Vk(v))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keysyms() {
        assert_eq!(from_keysym(0x61), Some(Key::Char('a')));
        assert_eq!(from_keysym(0x41), Some(Key::Char('A')));
        assert_eq!(from_keysym(0xe9), Some(Key::Char('é')));
        assert_eq!(from_keysym(0x0100_20ac), Some(Key::Char('€')));
        assert_eq!(from_keysym(0xff0d), Some(Key::Vk(vk::RETURN)));
        assert_eq!(from_keysym(0xffc9), Some(Key::Vk(vk::F1 + 11)));
        assert_eq!(from_keysym(0xffeb), Some(Key::Vk(vk::LWIN)));
        assert_eq!(from_keysym(0xffb7), Some(Key::Vk(vk::NUMPAD0 + 7)));
        assert_eq!(from_keysym(0x1234), None);
    }
}
