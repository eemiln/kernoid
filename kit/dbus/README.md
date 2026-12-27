<!-- SPDX-License-Identifier: MIT -->
# kernoid-dbus

A small D-Bus client for desktop programs on Linux and other Unix systems, written from the D-Bus Specification: the
session bus, the login `EXTERNAL`, calls, signals, and objects other programs call. Blocking, on the standard library,
without `unsafe` code, a procedural macro or an async runtime.

```rust,no_run
use kernoid_dbus::{Bus, Call, Value};

fn main() -> Result<(), kernoid_dbus::Error> {
    let mut bus = Bus::session()?;
    let reply = bus.call(&Call {
        destination: "org.freedesktop.Notifications",
        path: "/org/freedesktop/Notifications",
        interface: "org.freedesktop.Notifications",
        member: "GetCapabilities",
        body: vec![],
    })?;
    println!("{reply:?}");
    Ok(())
}
```

An object of one's own implements `Object` and is offered with `Bus::serve`; whenever the bus waits – for the reply to a
call, or in `Bus::next_signal` –, it answers what others ask of it. A `Sender` sends signals from other threads and
ends the connection.

Not here: the system bus, file descriptors (type `h`), and code generated from introspection data.
