// SPDX-License-Identifier: MIT
#![doc = include_str!("../README.md")]

mod notification;
pub use notification::Notification;

/// Unix with a desktop that is spoken to over D-Bus.
#[cfg(all(unix, not(any(target_os = "macos", target_os = "ios", target_os = "android"))))]
mod linux;

/// What goes wrong at the desktop.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum Error {
    /// The system has no such thing for this program: no session bus, no app bundle, a system that is not a desktop.
    #[error("{0}")]
    Unavailable(String),
    /// The system refused.
    #[error("{0}")]
    System(String),
}
