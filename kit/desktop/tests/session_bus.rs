// SPDX-License-Identifier: MIT
//! Notifications and the tray icon against a real session bus and what stands in for a desktop: a notification server, and
//! a panel with its StatusNotifierWatcher. Run with `KERNOID_TEST_SESSION_BUS=1` on a bus without a desktop:
//! `dbus-run-session -- cargo test -p kernoid-desktop`.
#![cfg(all(unix, not(any(target_os = "macos", target_os = "ios", target_os = "android"))))]

use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

use kernoid_dbus::{Bus, Call, Object, Refusal, Value};
use kernoid_desktop::{Error, Icon, Item, Look, Notification, Tray, View};

const WATCHER: &str = "org.kde.StatusNotifierWatcher";
const ITEM: &str = "org.kde.StatusNotifierItem";
const MENU: &str = "com.canonical.dbusmenu";
const PROPERTIES: &str = "org.freedesktop.DBus.Properties";
const SOON: Duration = Duration::from_secs(5);

/// One icon at a time: the panel of one test would hear of the other's.
static ICONS: std::sync::Mutex<()> = std::sync::Mutex::new(());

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

struct Watcher {
    registered: Sender<String>,
}

impl Object for Watcher {
    fn introspection(&self) -> String {
        String::new()
    }

    fn properties(&self, _: &str) -> Vec<(&'static str, Value)> {
        vec![("IsStatusNotifierHostRegistered", true.into())]
    }

    fn call(&mut self, interface: &str, member: &str, body: &[Value]) -> Result<Vec<Value>, Refusal> {
        match member {
            "RegisterStatusNotifierItem" => {
                self.registered.send(body[0].as_str().unwrap().to_owned()).unwrap();
                Ok(vec![])
            }
            _ => Err(Refusal::no_method(interface, member)),
        }
    }
}

/// The panel's side of an icon.
struct Panel {
    bus: Bus,
    item: String,
}

impl Panel {
    fn call(
        &mut self,
        path: &str,
        interface: &str,
        member: &str,
        body: Vec<Value>,
    ) -> Result<Vec<Value>, kernoid_dbus::Error> {
        self.bus.call(&Call { destination: &self.item, path, interface, member, body })
    }

    fn property(&mut self, name: &str) -> Value {
        self.call("/StatusNotifierItem", PROPERTIES, "Get", vec![ITEM.into(), name.into()]).unwrap().remove(0)
    }

    fn menu(&mut self, member: &str, body: Vec<Value>) -> Result<Vec<Value>, kernoid_dbus::Error> {
        let path = self.property("Menu").as_str().unwrap().to_owned();
        self.call(&path, MENU, member, body)
    }

    /// The lines of the menu as text: number, label, marks, those of submenus indented.
    fn lines(&mut self) -> Vec<(i32, String)> {
        let reply = self.menu("GetLayout", vec![0i32.into(), (-1i32).into(), Value::strings::<&str>([])]).unwrap();
        let mut lines = Vec::new();
        read(&reply[1], 0, &mut lines);
        lines
    }

    /// The next signal of the icon or its menu – the bus sends some of its own.
    fn signal(&mut self) -> kernoid_dbus::Message {
        loop {
            let signal = self.bus.next_signal(Some(SOON)).unwrap();
            if matches!(signal.interface.as_deref(), Some(ITEM | MENU)) {
                return signal;
            }
        }
    }

    fn click(&mut self, id: i32) -> Result<(), kernoid_dbus::Error> {
        self.menu("Event", vec![id.into(), "clicked".into(), Value::variant(""), 0u32.into()]).map(drop)
    }
}

fn read(line: &Value, depth: usize, lines: &mut Vec<(i32, String)>) {
    let [id, properties, children] = line.as_struct().unwrap() else { panic!("{line:?}") };
    if depth > 0 {
        let text = |name: &str| properties.get(name).and_then(Value::as_str).unwrap_or_default().to_owned();
        let mut label = "  ".repeat(depth - 1) + &text("label") + if text("type") == "separator" { "---" } else { "" };
        if text("toggle-type") == "checkmark" {
            let state = properties.get("toggle-state").and_then(Value::as_i32);
            label += if state == Some(1) { " [x]" } else { " [ ]" };
        }
        if properties.get("enabled").and_then(Value::as_bool) == Some(false) {
            label += " (grey)";
        }
        lines.push((id.as_i32().unwrap(), label));
    }
    for child in children.as_array().unwrap() {
        read(child, depth + 1, lines);
    }
}

fn wait_until(what: impl Fn() -> bool) {
    let start = Instant::now();
    while !what() {
        assert!(start.elapsed() < SOON);
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn labels(lines: &[(i32, String)]) -> Vec<&str> {
    lines.iter().map(|(_, label)| label.as_str()).collect()
}

fn view(status: &str, login: bool) -> View<&'static str> {
    View {
        tooltip: format!("Tray: {status}"),
        menu: vec![
            Item::note(status),
            Item::separator(),
            Item::submenu("vm_1", vec![Item::new("Stop", "stop"), Item::new("Start", "start").enabled(false)]),
            Item::check("Start at login", login, "login"),
        ],
    }
}

#[test]
fn an_icon_with_a_menu() {
    if !session_bus() {
        return;
    }
    let _alone = ICONS.lock().unwrap();
    let icon = Icon::rgba(2, 1, [1, 2, 3, 4, 5, 6, 7, 8]).unwrap();
    let (chosen, messages): (_, Receiver<&str>) = channel();
    let look = Look::new("test", vec![icon]).on_click("open");
    let tray = Tray::start(look, view("starting", false), move |message| chosen.send(message).unwrap()).unwrap();
    assert!(!tray.visible(), "there is no panel yet");

    // The panel comes later, and hears of the icon.
    let (registered, items) = channel();
    let (sender, thread) = serve(WATCHER, "/StatusNotifierWatcher", Watcher { registered: registered.clone() });
    let mut panel = Panel { bus: Bus::session().unwrap(), item: items.recv_timeout(SOON).unwrap() };
    wait_until(|| tray.visible());

    assert_eq!(panel.property("Id").as_str(), Some("test"));
    assert_eq!(panel.property("ItemIsMenu").as_bool(), Some(false));
    let pixmaps = panel.property("IconPixmap");
    let pixmap = pixmaps.as_array().unwrap()[0].as_struct().unwrap();
    assert_eq!((pixmap[0].as_i32(), pixmap[1].as_i32()), (Some(2), Some(1)));
    assert_eq!(pixmap[2].to_bytes().unwrap(), [4, 1, 2, 3, 8, 5, 6, 7]);
    assert_eq!(panel.property("ToolTip").as_struct().unwrap()[3].as_str(), Some("Tray: starting"));
    panel.call("/StatusNotifierItem", ITEM, "Activate", vec![0i32.into(), 0i32.into()]).unwrap();
    assert_eq!(messages.recv_timeout(SOON), Ok("open"));

    let before = panel.lines();
    let expected = ["starting (grey)", "---", "vm__1", "  Stop", "  Start (grey)", "Start at login [ ]"];
    assert_eq!(labels(&before), expected);
    let (stop, start, login) = (before[3].0, before[4].0, before[5].0);
    panel.click(stop).unwrap();
    assert_eq!(messages.recv_timeout(SOON), Ok("stop"));
    panel.click(start).unwrap();
    assert!(panel.click(999).is_err());

    // Only the check mark: no new layout, but the properties of its line.
    panel.bus.add_match(&format!("type='signal',interface='{MENU}'")).unwrap();
    panel.bus.add_match(&format!("type='signal',interface='{ITEM}'")).unwrap();
    tray.set(view("starting", true));
    let signal = panel.signal();
    assert_eq!(signal.member.as_deref(), Some("ItemsPropertiesUpdated"));
    let changed = signal.body[0].as_array().unwrap();
    assert_eq!(changed.len(), 1);
    assert_eq!(changed[0].as_struct().unwrap()[0].as_i32(), Some(login));
    // The same again: nothing to tell. Then another status: another layout and tooltip, the other numbers as before.
    tray.set(view("starting", true));
    tray.set(view("running", true));
    let signals: Vec<_> = (0..2).map(|_| panel.signal().member.unwrap()).collect();
    assert_eq!(signals, ["LayoutUpdated", "NewToolTip"]);
    let after = panel.lines();
    assert_eq!(labels(&after)[0], "running (grey)");
    assert_eq!(labels(&after)[5], "Start at login [x]");
    assert_eq!(after[1..].iter().map(|l| l.0).collect::<Vec<_>>(), before[1..].iter().map(|l| l.0).collect::<Vec<_>>());
    assert!(after[0].0 != before[0].0 && panel.click(before[0].0).is_err());
    panel.click(login).unwrap();
    // "start" was grey, so that this is the next message.
    assert_eq!(messages.recv_timeout(SOON), Ok("login"));

    // The panel ends and starts again.
    sender.close();
    thread.join().unwrap();
    wait_until(|| !tray.visible());
    let (sender, thread) = serve(WATCHER, "/StatusNotifierWatcher", Watcher { registered });
    assert_eq!(items.recv_timeout(SOON).unwrap(), panel.item);
    wait_until(|| tray.visible());

    drop(tray);
    let mut bus = Bus::session().unwrap();
    assert!(!bus.has_owner(&panel.item).unwrap());
    sender.close();
    thread.join().unwrap();
}

/// Without a message for the click, the panel is to open the menu; and a callback may drop the icon itself.
#[test]
fn a_click_opens_the_menu() {
    if !session_bus() {
        return;
    }
    let _alone = ICONS.lock().unwrap();
    let icon = Icon::rgba(1, 1, [0; 4]).unwrap();
    let slot = std::sync::Arc::new(std::sync::Mutex::new(None));
    let (own, (chosen, messages)) = (slot.clone(), channel());
    let quit = move |message| {
        own.lock().unwrap().take();
        chosen.send(message).unwrap();
    };
    let view = View { tooltip: String::new(), menu: vec![Item::new("Quit", "quit")] };
    *slot.lock().unwrap() = Some(Tray::start(Look::new("test2", vec![icon]), view, quit).unwrap());
    let mut bus = Bus::session().unwrap();
    let names = Call {
        destination: "org.freedesktop.DBus",
        path: "/org/freedesktop/DBus",
        interface: "org.freedesktop.DBus",
        member: "ListNames",
        body: vec![],
    };
    let names = bus.call(&names).unwrap();
    let start = format!("{ITEM}-{}-", std::process::id());
    let items = names[0].as_array().unwrap().iter().filter_map(Value::as_str).filter(|name| name.starts_with(&start));
    let items: Vec<String> = items.map(str::to_owned).collect();
    let mut panels = items.into_iter().map(|item| Panel { bus: Bus::session().unwrap(), item });
    let mut panel =
        panels.find_map(|mut panel| (panel.property("Id").as_str() == Some("test2")).then_some(panel)).unwrap();
    assert_eq!(panel.property("ItemIsMenu").as_bool(), Some(true));
    let activate = panel.call("/StatusNotifierItem", ITEM, "Activate", vec![0i32.into(), 0i32.into()]);
    assert!(matches!(activate, Err(kernoid_dbus::Error::Refused { name, .. }) if name.ends_with(".UnknownMethod")));
    let id = panel.lines()[0].0;
    // The answer may not come: the connection ends within the call.
    let _ = panel.click(id);
    assert_eq!(messages.recv_timeout(SOON), Ok("quit"));
}
