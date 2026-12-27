// SPDX-License-Identifier: MIT
//! The Desktop Notifications Specification 1.3.

use kernoid_dbus::{Bus, Call, Value};

use crate::{Error, Notification};

pub fn show(notification: &Notification) -> Result<(), Error> {
    let mut bus = Bus::session()?;
    let mut call = |member, body| {
        bus.call(&Call {
            destination: "org.freedesktop.Notifications",
            path: "/org/freedesktop/Notifications",
            interface: "org.freedesktop.Notifications",
            member,
            body,
        })
    };
    // A server that reads markup in the text would take `<` and `&` for it.
    let capabilities = call("GetCapabilities", vec![])?;
    let markup = capabilities.first().and_then(Value::as_array).unwrap_or_default();
    let body = if markup.iter().any(|capability| capability.as_str() == Some("body-markup")) {
        notification.body.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
    } else {
        notification.body.clone()
    };
    call(
        "Notify",
        vec![
            notification.app.as_str().into(),
            // Replaces none.
            0u32.into(),
            notification.icon.as_str().into(),
            notification.title.as_str().into(),
            body.into(),
            // No actions, no hints; it goes when the server's own time is up.
            Value::strings::<&str>([]),
            Value::dict::<&str>([]),
            (-1i32).into(),
        ],
    )?;
    Ok(())
}
