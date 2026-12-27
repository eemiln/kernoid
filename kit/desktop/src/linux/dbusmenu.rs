// SPDX-License-Identifier: MIT
//! The menu over D-Bus: `com.canonical.dbusmenu`, version 3 (libdbusmenu's `dbus-menu.xml`). The panel asks for the lines and
//! their properties, draws the menu itself and says what was chosen.

use std::sync::{Arc, Mutex};

use kernoid_dbus::{Object, Refusal, Sender, Value};

use super::tray::lock;
use crate::menu::{Content, Entry, Kind};
use crate::tray::{Event, Report};

pub const PATH: &str = "/MenuBar";
const INTERFACE: &str = "com.canonical.dbusmenu";

/// The menu now, with the number of its layout.
#[derive(Debug)]
pub struct State {
    pub content: Content,
    revision: u32,
}

impl State {
    pub fn new(content: Content) -> State {
        State { content, revision: 1 }
    }

    /// Takes another menu and tells the panel what changed: the lines, the properties of lines that stay, or both.
    pub fn replace(&mut self, content: Content, bus: &Sender) -> Result<(), kernoid_dbus::Error> {
        let old = std::mem::replace(&mut self.content, content);
        let (before, now) = (flat(&old.entries), flat(&self.content.entries));
        if tree(&old.entries) != tree(&self.content.entries) {
            self.revision = self.revision.wrapping_add(1);
            bus.emit(PATH, INTERFACE, "LayoutUpdated", vec![self.revision.into(), 0i32.into()])?;
        }
        let changed: Vec<Value> = now
            .iter()
            .filter(|entry| before.iter().any(|old| old.id == entry.id && properties(old) != properties(entry)))
            .map(|entry| Value::Struct(vec![number(entry.id), Value::dict(properties(entry))]))
            .collect();
        if !changed.is_empty() {
            let (changed, removed) = (Value::Array("(ia{sv})".into(), changed), Value::Array("(ias)".into(), vec![]));
            bus.emit(PATH, INTERFACE, "ItemsPropertiesUpdated", vec![changed, removed])?;
        }
        Ok(())
    }
}

/// All lines, those of submenus after their own.
fn flat(entries: &[Entry]) -> Vec<&Entry> {
    let below = |entry| match entry {
        &Entry { kind: Kind::Submenu { ref entries, .. }, .. } => flat(entries),
        _ => vec![],
    };
    entries.iter().flat_map(|entry| [vec![entry], below(entry)].concat()).collect()
}

/// Which lines are where, without what they look like.
fn tree(entries: &[Entry]) -> Vec<(u32, usize)> {
    let count = |entry: &Entry| if let Kind::Submenu { entries, .. } = &entry.kind { entries.len() } else { 0 };
    flat(entries).into_iter().map(|entry| (entry.id, count(entry))).collect()
}

fn number(id: u32) -> Value {
    Value::I32(id as i32)
}

/// What a line looks like. Properties that can change are always there, also with their default: a panel keeps what it is
/// not told about.
fn properties(entry: &Entry) -> Vec<(&'static str, Value)> {
    // An underscore marks the key of an entry; two are one.
    let label = || entry.label.replace('_', "__").into();
    match &entry.kind {
        Kind::Separator => vec![("type", "separator".into())],
        Kind::Entry { enabled, checked } => {
            let mut properties = vec![("label", label()), ("enabled", (*enabled).into())];
            properties.push(("toggle-type", if checked.is_some() { "checkmark" } else { "" }.into()));
            properties.push(("toggle-state", checked.map_or(-1, i32::from).into()));
            properties
        }
        Kind::Submenu { enabled, .. } => {
            vec![("label", label()), ("enabled", (*enabled).into()), ("children-display", "submenu".into())]
        }
    }
}

/// The properties asked for; no names are all.
fn chosen(properties: Vec<(&'static str, Value)>, names: &[&str]) -> Value {
    Value::dict(properties.into_iter().filter(|(name, _)| names.is_empty() || names.contains(name)))
}

/// A line with what is below it, `depth` levels (all, if negative), as `(ia{sv}av)`.
fn layout(id: u32, properties: Vec<(&'static str, Value)>, below: &[Entry], depth: i32, names: &[&str]) -> Value {
    let child = |entry: &Entry| {
        let below = if let Kind::Submenu { entries, .. } = &entry.kind { entries.as_slice() } else { &[] };
        Value::variant(layout(entry.id, self::properties(entry), below, depth.saturating_sub(1), names))
    };
    let children = if depth == 0 { vec![] } else { below.iter().map(child).collect() };
    Value::Struct(vec![number(id), chosen(properties, names), Value::Array("v".into(), children)])
}

/// The top of the menu has the number zero.
fn root() -> Vec<(&'static str, Value)> {
    vec![("children-display", "submenu".into())]
}

/// The object with the menu.
pub struct Menu {
    pub state: Arc<Mutex<State>>,
    pub report: Arc<Report>,
}

impl Menu {
    /// The properties of the line `id`.
    fn of(state: &State, id: i32) -> Option<Vec<(&'static str, Value)>> {
        match id {
            0 => Some(root()),
            _ => flat(&state.content.entries).into_iter().find(|entry| entry.id as i32 == id).map(properties),
        }
    }

    /// What the person did with a line; false if there is none of that number.
    fn event(&self, id: i32, event: &str) -> bool {
        let known = Menu::of(&lock(&self.state), id).is_some();
        if known && event == "clicked" {
            (self.report)(Event::Entry(id as u32));
        }
        known
    }
}

impl Object for Menu {
    fn introspection(&self) -> String {
        INTROSPECTION.into()
    }

    fn properties(&self, interface: &str) -> Vec<(&'static str, Value)> {
        if interface != INTERFACE {
            return vec![];
        }
        vec![
            ("Version", 3u32.into()),
            ("TextDirection", "ltr".into()),
            ("Status", "normal".into()),
            ("IconThemePath", Value::strings::<&str>([])),
        ]
    }

    fn call(&mut self, interface: &str, member: &str, body: &[Value]) -> Result<Vec<Value>, Refusal> {
        if interface != INTERFACE {
            return Err(Refusal::no_method(interface, member));
        }
        let wrong = || Refusal::arguments(member);
        let id = |at: usize| body.get(at).and_then(Value::as_i32).ok_or_else(wrong);
        let list = |at: usize| body.get(at).and_then(Value::as_array).ok_or_else(wrong);
        let names = |at: usize| Ok(list(at)?.iter().filter_map(Value::as_str).collect::<Vec<&str>>());
        let unknown = |id: i32| Refusal {
            name: "org.freedesktop.DBus.Error.InvalidArgs".into(),
            detail: format!("the menu has no line {id}"),
        };
        match member {
            "GetLayout" => {
                let (parent, depth, names) = (id(0)?, id(1)?, names(2)?);
                let state = lock(&self.state);
                let entries = &state.content.entries;
                let layout = if parent == 0 {
                    layout(0, root(), entries, depth, &names)
                } else {
                    let entry = flat(entries).into_iter().find(|entry| entry.id as i32 == parent);
                    let entry = entry.ok_or_else(|| unknown(parent))?;
                    let below = if let Kind::Submenu { entries, .. } = &entry.kind { entries.as_slice() } else { &[] };
                    layout(entry.id, properties(entry), below, depth, &names)
                };
                Ok(vec![state.revision.into(), layout])
            }
            "GetGroupProperties" => {
                let (ids, names) = (list(0)?, names(1)?);
                let state = lock(&self.state);
                let all: Vec<i32> = if ids.is_empty() {
                    std::iter::once(0).chain(flat(&state.content.entries).iter().map(|e| e.id as i32)).collect()
                } else {
                    ids.iter().filter_map(Value::as_i32).collect()
                };
                let lines = all
                    .into_iter()
                    .filter_map(|id| Some(Value::Struct(vec![id.into(), chosen(Menu::of(&state, id)?, &names)])));
                Ok(vec![Value::Array("(ia{sv})".into(), lines.collect())])
            }
            "GetProperty" => {
                let (id, name) = (id(0)?, body.get(1).and_then(Value::as_str).ok_or_else(wrong)?);
                let properties = Menu::of(&lock(&self.state), id).ok_or_else(|| unknown(id))?;
                let found = properties.into_iter().find(|(property, _)| *property == name);
                found.map(|(_, value)| vec![Value::variant(value)]).ok_or_else(wrong)
            }
            "Event" => {
                let (id, event) = (id(0)?, body.get(1).and_then(Value::as_str).ok_or_else(wrong)?);
                if self.event(id, event) { Ok(vec![]) } else { Err(unknown(id)) }
            }
            "EventGroup" => {
                let mut wrong_ids = Vec::new();
                for event in list(0)? {
                    let fields = event.as_struct().unwrap_or_default();
                    let id = fields.first().and_then(Value::as_i32).ok_or_else(wrong)?;
                    if !self.event(id, fields.get(1).and_then(Value::as_str).unwrap_or_default()) {
                        wrong_ids.push(id.into());
                    }
                }
                Ok(vec![Value::Array("i".into(), wrong_ids)])
            }
            // The menu is always as it was last told.
            "AboutToShow" => Ok(vec![false.into()]),
            "AboutToShowGroup" => Ok(vec![Value::Array("i".into(), vec![]), Value::Array("i".into(), vec![])]),
            _ => Err(Refusal::no_method(interface, member)),
        }
    }
}

const INTROSPECTION: &str = r#"<interface name="com.canonical.dbusmenu">
<property name="Version" type="u" access="read"/>
<property name="TextDirection" type="s" access="read"/>
<property name="Status" type="s" access="read"/>
<property name="IconThemePath" type="as" access="read"/>
<method name="GetLayout"><arg name="parentId" type="i" direction="in"/><arg name="recursionDepth" type="i" direction="in"/><arg name="propertyNames" type="as" direction="in"/><arg name="revision" type="u" direction="out"/><arg name="layout" type="(ia{sv}av)" direction="out"/></method>
<method name="GetGroupProperties"><arg name="ids" type="ai" direction="in"/><arg name="propertyNames" type="as" direction="in"/><arg name="properties" type="a(ia{sv})" direction="out"/></method>
<method name="GetProperty"><arg name="id" type="i" direction="in"/><arg name="name" type="s" direction="in"/><arg name="value" type="v" direction="out"/></method>
<method name="Event"><arg name="id" type="i" direction="in"/><arg name="eventId" type="s" direction="in"/><arg name="data" type="v" direction="in"/><arg name="timestamp" type="u" direction="in"/></method>
<method name="EventGroup"><arg name="events" type="a(isvu)" direction="in"/><arg name="idErrors" type="ai" direction="out"/></method>
<method name="AboutToShow"><arg name="id" type="i" direction="in"/><arg name="needUpdate" type="b" direction="out"/></method>
<method name="AboutToShowGroup"><arg name="ids" type="ai" direction="in"/><arg name="updatesNeeded" type="ai" direction="out"/><arg name="idErrors" type="ai" direction="out"/></method>
<signal name="ItemsPropertiesUpdated"><arg name="updatedProps" type="a(ia{sv})"/><arg name="removedProps" type="a(ias)"/></signal>
<signal name="LayoutUpdated"><arg name="revision" type="u"/><arg name="parent" type="i"/></signal>
</interface>
"#;
