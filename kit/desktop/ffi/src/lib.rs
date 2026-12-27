// SPDX-License-Identifier: MIT
//! The desktop interfaces of macOS and Windows behind safe functions, for kernoid-desktop, which has the documentation and
//! everything that is not a call of the system. The same on both, but for `run`, which macOS alone needs; nothing on other
//! systems.

#[cfg(any(target_os = "macos", windows))]
mod look;
#[cfg(any(target_os = "macos", windows))]
pub use look::*;

#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "macos")]
pub use macos::*;

#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub use windows::*;
