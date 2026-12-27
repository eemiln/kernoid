// SPDX-License-Identifier: MIT
//! macOS: AppKit's status bar and UserNotifications.

mod main_thread;
mod notification;
mod status_icon;

pub use main_thread::run;
pub use notification::{in_an_app, notify};
pub use status_icon::StatusIcon;
