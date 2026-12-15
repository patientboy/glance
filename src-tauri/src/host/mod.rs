//! "Share this computer": a VNC (RFB) server inside Glance. See docs/design/windows-sharing.md.
//!
//! The protocol core (`fb`, `pixel`, `encode`, `server`) is platform-independent and tested
//! against Glance's own client. Screen capture and input injection are per platform.

// The server isn't wired to the UI until the listener lands.
#![allow(dead_code)]

#[cfg(desktop)]
pub mod clipboard;
pub mod encode;
pub mod fb;
pub mod keys;
pub mod pixel;
pub mod server;
pub mod tight;
#[cfg(windows)]
pub mod win;

#[cfg(test)]
mod tests;
