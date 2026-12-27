// SPDX-License-Identifier: MIT
//! The icon as a StatusNotifierItem (freedesktop.org's draft as KDE has it, `org.kde.StatusNotifierItem`): an object on the
//! session bus that a watcher is told of and that panels read and call.

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;

use kernoid_dbus::{Bus, Call, Object, Refusal, Sender, Value};

use super::dbusmenu::{self, Menu, State};
use crate::Error;
use crate::menu::Content;
use crate::tray::{Event, Look, Report};

const PATH: &str = "/StatusNotifierItem";
const INTERFACE: &str = "org.kde.StatusNotifierItem";
const WATCHER: &str = "org.kde.StatusNotifierWatcher";
const WATCHER_PATH: &str = "/StatusNotifierWatcher";

pub fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The icon on the bus and the thread that answers for it.
#[derive(Debug)]
pub struct Shown {
    state: Arc<Mutex<State>>,
    visible: Arc<AtomicBool>,
    bus: Sender,
    thread: Option<JoinHandle<()>>,
}

impl Shown {
    pub fn start(look: Look<()>, content: Content, report: Report) -> Result<Shown, Error> {
        static COUNT: AtomicU32 = AtomicU32::new(1);
        let mut bus = Bus::session()?;
        let name = format!("{INTERFACE}-{}-{}", std::process::id(), COUNT.fetch_add(1, Ordering::Relaxed));
        bus.request_name(&name)?;
        let state = Arc::new(Mutex::new(State::new(content)));
        let report = Arc::new(report);
        bus.serve(PATH, Item { look, state: state.clone(), report: report.clone() });
        bus.serve(dbusmenu::PATH, Menu { state: state.clone(), report });
        // A panel that starts, or starts again, and the watcher's word that there is a place for icons.
        bus.add_match(&format!(
            "type='signal',interface='org.freedesktop.DBus',member='NameOwnerChanged',arg0='{WATCHER}'"
        ))?;
        bus.add_match(&format!("type='signal',interface='{WATCHER}'"))?;

        let visible = Arc::new(AtomicBool::new(register(&mut bus, &name)));
        let mut shown = Shown { state, visible: visible.clone(), bus: bus.sender(), thread: None };
        let serve = move || {
            while let Ok(signal) = bus.next_signal(None) {
                let host = match (signal.interface.as_deref(), signal.member.as_deref()) {
                    (Some("org.freedesktop.DBus"), Some("NameOwnerChanged")) => {
                        // Name, owner before, owner now.
                        let watcher = signal.body.first().and_then(Value::as_str) == Some(WATCHER);
                        let owned = signal.body.get(2).and_then(Value::as_str).is_some_and(|owner| !owner.is_empty());
                        watcher.then(|| owned && register(&mut bus, &name))
                    }
                    (Some(WATCHER), Some("StatusNotifierHostRegistered" | "StatusNotifierHostUnregistered")) => {
                        Some(has_host(&mut bus))
                    }
                    _ => None,
                };
                if let Some(host) = host {
                    visible.store(host, Ordering::Relaxed);
                }
            }
            visible.store(false, Ordering::Relaxed);
        };
        let thread = std::thread::Builder::new().name("tray".into()).spawn(serve);
        shown.thread = Some(thread.map_err(|e| Error::System(format!("a thread for the icon: {e}")))?);
        Ok(shown)
    }

    pub fn set(&self, content: Content) {
        let mut state = lock(&self.state);
        let tooltip = content.tooltip != state.content.tooltip;
        // An error is the end of the session bus, which the thread notices.
        let _ = state.replace(content, &self.bus);
        if tooltip {
            let _ = self.bus.emit(PATH, INTERFACE, "NewToolTip", vec![]);
        }
    }

    pub fn visible(&self) -> bool {
        self.visible.load(Ordering::Relaxed)
    }
}

impl Drop for Shown {
    fn drop(&mut self) {
        // Panels take the icon away when its name leaves the bus.
        self.bus.close();
        if let Some(thread) = self.thread.take().filter(|thread| thread.thread().id() != std::thread::current().id()) {
            let _ = thread.join();
        }
    }
}

/// Tells the watcher of the icon; whether there is one, with a panel that shows icons.
fn register(bus: &mut Bus, name: &str) -> bool {
    // Asked first: a call would have the bus start a watcher where one can be started.
    if !bus.has_owner(WATCHER).unwrap_or(false) {
        return false;
    }
    let call = Call {
        destination: WATCHER,
        path: WATCHER_PATH,
        interface: WATCHER,
        member: "RegisterStatusNotifierItem",
        body: vec![name.into()],
    };
    bus.call(&call).is_ok() && has_host(bus)
}

/// Whether a panel shows icons.
fn has_host(bus: &mut Bus) -> bool {
    let reply = bus.call(&Call {
        destination: WATCHER,
        path: WATCHER_PATH,
        interface: "org.freedesktop.DBus.Properties",
        member: "Get",
        body: vec![WATCHER.into(), "IsStatusNotifierHostRegistered".into()],
    });
    reply.is_ok_and(|reply| reply.first().and_then(Value::as_bool) == Some(true))
}

/// The object with the icon.
struct Item {
    look: Look<()>,
    state: Arc<Mutex<State>>,
    report: Arc<Report>,
}

impl Item {
    /// The images as `a(iiay)`: width, height, and the pixels as alpha, red, green, blue.
    fn pixmaps(&self) -> Value {
        let pixmap = |icon: &crate::Icon| {
            let argb: Vec<u8> = icon.rgba.as_chunks().0.iter().flat_map(|[r, g, b, a]| [*a, *r, *g, *b]).collect();
            Value::Struct(vec![(icon.width as i32).into(), (icon.height as i32).into(), Value::bytes(&argb)])
        };
        Value::Array(PIXMAP.into(), self.look.icons.iter().map(pixmap).collect())
    }
}

const PIXMAP: &str = "(iiay)";

impl Object for Item {
    fn introspection(&self) -> String {
        INTROSPECTION.into()
    }

    fn properties(&self, interface: &str) -> Vec<(&'static str, Value)> {
        if interface != INTERFACE {
            return vec![];
        }
        let none = || Value::Array(PIXMAP.into(), vec![]);
        let name = || Value::from(self.look.name.as_str());
        let tooltip = lock(&self.state).content.tooltip.clone();
        vec![
            ("Category", "ApplicationStatus".into()),
            ("Id", name()),
            ("Title", name()),
            ("Status", "Active".into()),
            ("WindowId", 0i32.into()),
            ("IconThemePath", "".into()),
            ("IconName", "".into()),
            ("IconPixmap", self.pixmaps()),
            ("OverlayIconName", "".into()),
            ("OverlayIconPixmap", none()),
            ("AttentionIconName", "".into()),
            ("AttentionIconPixmap", none()),
            ("AttentionMovieName", "".into()),
            // An icon by name and by pixels, a title and a text.
            ("ToolTip", Value::Struct(vec!["".into(), none(), name(), tooltip.into()])),
            ("ItemIsMenu", (!self.look.clicks()).into()),
            ("Menu", Value::Path(dbusmenu::PATH.into())),
        ]
    }

    fn call(&mut self, interface: &str, member: &str, _: &[Value]) -> Result<Vec<Value>, Refusal> {
        match (interface, member) {
            // Without a message for the click the panel is told that there is no such method, and opens the menu.
            (INTERFACE, "Activate") if self.look.clicks() => {
                (self.report)(Event::Click);
                Ok(vec![])
            }
            // Nothing happens on these, and it is no error that they come.
            (INTERFACE, "SecondaryActivate" | "Scroll" | "ProvideXdgActivationToken") => Ok(vec![]),
            _ => Err(Refusal::no_method(interface, member)),
        }
    }
}

const INTROSPECTION: &str = r#"<interface name="org.kde.StatusNotifierItem">
<property name="Category" type="s" access="read"/>
<property name="Id" type="s" access="read"/>
<property name="Title" type="s" access="read"/>
<property name="Status" type="s" access="read"/>
<property name="WindowId" type="i" access="read"/>
<property name="IconThemePath" type="s" access="read"/>
<property name="IconName" type="s" access="read"/>
<property name="IconPixmap" type="a(iiay)" access="read"/>
<property name="OverlayIconName" type="s" access="read"/>
<property name="OverlayIconPixmap" type="a(iiay)" access="read"/>
<property name="AttentionIconName" type="s" access="read"/>
<property name="AttentionIconPixmap" type="a(iiay)" access="read"/>
<property name="AttentionMovieName" type="s" access="read"/>
<property name="ToolTip" type="(sa(iiay)ss)" access="read"/>
<property name="ItemIsMenu" type="b" access="read"/>
<property name="Menu" type="o" access="read"/>
<method name="Activate"><arg name="x" type="i" direction="in"/><arg name="y" type="i" direction="in"/></method>
<method name="SecondaryActivate"><arg name="x" type="i" direction="in"/><arg name="y" type="i" direction="in"/></method>
<method name="Scroll"><arg name="delta" type="i" direction="in"/><arg name="orientation" type="s" direction="in"/></method>
<method name="ProvideXdgActivationToken"><arg name="token" type="s" direction="in"/></method>
<signal name="NewToolTip"/>
</interface>
"#;
