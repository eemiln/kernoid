// SPDX-License-Identifier: MIT
use crate::Error;

/// A notification of the desktop: a title and a text, plain and without buttons.
///
/// - **Linux:** `org.freedesktop.Notifications` on the session bus.
/// - **macOS:** UserNotifications. Only for a program in an app bundle; the first time macOS asks the person whether the app
///   may, and [`Notification::show`] waits for the answer.
/// - **Windows:** a notification of the notification area, a toast since Windows 10. While it is there, so is an icon; it
///   goes when the program ends.
#[derive(Debug, Clone, PartialEq, Eq)]
#[must_use = "a notification is seen once it is shown"]
pub struct Notification {
    pub(crate) app: String,
    pub(crate) title: String,
    pub(crate) body: String,
    pub(crate) icon: String,
}

impl Notification {
    /// A notification of the program `app`, as the person knows it (macOS takes the name of the app bundle).
    pub fn new(app: &str, title: &str) -> Notification {
        Notification { app: app.into(), title: title.into(), body: String::new(), icon: String::new() }
    }

    /// The text below the title.
    pub fn body(mut self, body: &str) -> Notification {
        body.clone_into(&mut self.body);
        self
    }

    /// The name of an icon in the desktop's theme, or a file (Linux; elsewhere it is the app's or the system's).
    pub fn icon(mut self, icon: &str) -> Notification {
        icon.clone_into(&mut self.icon);
        self
    }

    /// Shows it. It blocks until the system has it: not on the thread of a user interface.
    pub fn show(&self) -> Result<(), Error> {
        show(self)
    }
}

#[cfg(all(unix, not(any(target_os = "macos", target_os = "ios", target_os = "android"))))]
use crate::linux::notification::show;

#[cfg(target_os = "macos")]
fn show(notification: &Notification) -> Result<(), Error> {
    if !kernoid_desktop_ffi::in_an_app() {
        return Err(Error::Unavailable("macOS shows notifications of programs in an app bundle alone".into()));
    }
    kernoid_desktop_ffi::notify(&notification.title, &notification.body).map_err(Error::System)
}

#[cfg(windows)]
fn show(notification: &Notification) -> Result<(), Error> {
    kernoid_desktop_ffi::notify(&notification.app, &notification.title, &notification.body).map_err(Error::System)
}

/// Phones have their own way, WebAssembly none.
#[cfg(any(target_os = "ios", target_os = "android", not(any(unix, windows))))]
fn show(_: &Notification) -> Result<(), Error> {
    Err(Error::Unavailable("no desktop on this system".into()))
}
