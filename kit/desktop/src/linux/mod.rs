// SPDX-License-Identifier: MIT
//! Linux and other Unix systems: the freedesktop.org interfaces on the session bus.

mod dbusmenu;
pub mod notification;
pub mod tray;

impl From<kernoid_dbus::Error> for crate::Error {
    fn from(error: kernoid_dbus::Error) -> Self {
        match error {
            kernoid_dbus::Error::Unreachable(text) => crate::Error::Unavailable(text),
            other => crate::Error::System(other.to_string()),
        }
    }
}
