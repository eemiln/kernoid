// SPDX-License-Identifier: MIT
#![doc = include_str!("../README.md")]
#![cfg_attr(not(any(target_os = "macos", windows)), forbid(unsafe_code))]

// Where there is no place for an icon, nobody reads what it would show.
#[cfg_attr(any(target_os = "ios", target_os = "android", not(any(unix, windows))), allow(dead_code))]
mod menu;
mod notification;
#[cfg_attr(any(target_os = "ios", target_os = "android", not(any(unix, windows))), allow(dead_code))]
mod tray;
pub use menu::Item;
pub use notification::Notification;
pub use tray::{Icon, Look, Tray, View};

/// Unix with a desktop that is spoken to over D-Bus.
#[cfg(all(unix, not(any(target_os = "macos", target_os = "ios", target_os = "android"))))]
mod linux;
#[cfg(all(unix, not(any(target_os = "macos", target_os = "ios", target_os = "android"))))]
use linux::tray as platform;

#[cfg(target_os = "macos")]
#[allow(unsafe_code, reason = "AppKit and UserNotifications are Objective-C; each block says what it relies on")]
mod macos;
#[cfg(target_os = "macos")]
use macos as platform;

#[cfg(windows)]
#[allow(unsafe_code, reason = "the notification area is a C interface; each block says what it relies on")]
mod windows;
#[cfg(windows)]
use windows as platform;

/// Phones have no such icon, WebAssembly no desktop.
#[cfg(any(target_os = "ios", target_os = "android", not(any(unix, windows))))]
#[path = "none.rs"]
mod platform;

/// What goes wrong at the desktop.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum Error {
    /// The system has no such thing for this program: no session bus, no app bundle, a system that is not a desktop.
    #[error("{0}")]
    Unavailable(String),
    /// An image without the pixels its size asks for, or too large.
    #[error("an icon of {width} × {height} pixels cannot have {bytes} bytes")]
    Icon { width: u32, height: u32, bytes: usize },
    /// The system refused.
    #[error("{0}")]
    System(String),
}

/// Runs `program` and returns what it returns, with the event loop a [`Tray`] needs on macOS: there the main thread belongs to
/// the system, so `program` runs on another one, and the program is one of the menu bar, without an icon in the Dock. On
/// other systems it is simply called. To be called on the main thread.
///
/// When macOS itself ends the program – at logout –, the process ends without `program` returning.
pub fn run<T: Send>(program: impl FnOnce() -> T + Send) -> Result<T, Error> {
    #[cfg(target_os = "macos")]
    return macos::run(program);
    #[cfg(not(target_os = "macos"))]
    Ok(program())
}
