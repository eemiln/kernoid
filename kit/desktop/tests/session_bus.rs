// SPDX-License-Identifier: MIT
//! Notifications against a real session bus and what stands in for a desktop: a notification server. Run with `KERNOID_TEST_SESSION_BUS=1` on a bus without a desktop:
//! `dbus-run-session -- cargo test -p kernoid-desktop`.
#![cfg(all(unix, not(any(target_os = "macos", target_os = "ios", target_os = "android"))))]

use std::sync::mpsc::{Sender, channel};
use std::time::Duration;

use kernoid_dbus::{Bus, Object, Refusal, Value};
use kernoid_desktop::{Error, Notification};

const SOON: Duration = Duration::from_secs(5);

fn session_bus() -> bool {
    std::env::var_os("KERNOID_TEST_SESSION_BUS").is_some()
}

/// Serves `object` under a name until the returned sender closes the connection.
fn serve(name: &str, path: &str, object: impl Object + 'static) -> (kernoid_dbus::Sender, std::thread::JoinHandle<()>) {
    let mut bus = Bus::session().unwrap();
    bus.request_name(name).unwrap();
    bus.serve(path, object);
    let sender = bus.sender();
    (sender, std::thread::spawn(move || while bus.next_signal(None).is_ok() {}))
}

struct Notifications {
    capabilities: &'static [&'static str],
    seen: Sender<Vec<Value>>,
}

impl Object for Notifications {
    fn introspection(&self) -> String {
        String::new()
    }

    fn call(&mut self, interface: &str, member: &str, body: &[Value]) -> Result<Vec<Value>, Refusal> {
        match member {
            "GetCapabilities" => Ok(vec![Value::strings(self.capabilities.iter().copied())]),
            "Notify" => {
                self.seen.send(body.to_vec()).unwrap();
                Ok(vec![1u32.into()])
            }
            _ => Err(Refusal::no_method(interface, member)),
        }
    }
}

#[test]
fn a_notification() {
    if !session_bus() {
        return;
    }
    let notification = Notification::new("test", "A <title>").body("1 < 2 & 3").icon("test-icon");
    assert!(matches!(notification.show(), Err(Error::System(_))), "there is no server yet");
    for (capabilities, body) in [(&["body", "body-markup"][..], "1 &lt; 2 &amp; 3"), (&["body"][..], "1 < 2 & 3")] {
        let (seen, notified) = channel();
        let server = Notifications { capabilities, seen };
        let (sender, thread) = serve("org.freedesktop.Notifications", "/org/freedesktop/Notifications", server);
        notification.show().unwrap();
        let sent = notified.recv_timeout(SOON).unwrap();
        assert_eq!(sent.iter().map(Value::signature).collect::<String>(), "susssasa{sv}i");
        let texts: Vec<_> = [0, 2, 3, 4].iter().map(|at| sent[*at].as_str().unwrap()).collect();
        assert_eq!(texts, ["test", "test-icon", "A <title>", body]);
        sender.close();
        thread.join().unwrap();
    }
}
