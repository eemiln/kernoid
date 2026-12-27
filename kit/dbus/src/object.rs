// SPDX-License-Identifier: MIT
//! Objects of one's own on the bus, and what every object answers: `org.freedesktop.DBus.Properties`, `Introspectable`
//! and `Peer`.

use std::collections::{BTreeMap, BTreeSet};

use crate::{Message, Value};

/// An object others on the bus call and read. Offered with [`crate::Bus::serve`].
pub trait Object: Send {
    /// Its interfaces as introspection XML: the elements `<interface>`, without the `<node>` around them.
    fn introspection(&self) -> String;

    /// The properties of one of its interfaces as they are now.
    fn properties(&self, interface: &str) -> Vec<(&'static str, Value)> {
        let _ = interface;
        Vec::new()
    }

    /// Answers a call of `member` with the values of the reply. A method it does not have is [`Refusal::no_method`].
    fn call(&mut self, interface: &str, member: &str, body: &[Value]) -> Result<Vec<Value>, Refusal>;
}

/// An error as the answer to a call.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refusal {
    /// The error's name, such as `org.freedesktop.DBus.Error.InvalidArgs`.
    pub name: String,
    pub detail: String,
}

impl Refusal {
    fn standard(name: &str, detail: String) -> Refusal {
        Refusal { name: format!("org.freedesktop.DBus.Error.{name}"), detail }
    }

    /// There is no such method.
    pub fn no_method(interface: &str, member: &str) -> Refusal {
        Refusal::standard("UnknownMethod", format!("no method {member} of {interface}"))
    }

    /// The method takes other values.
    pub fn arguments(member: &str) -> Refusal {
        Refusal::standard("InvalidArgs", format!("{member} takes other arguments"))
    }
}

/// The objects a connection offers, by their paths.
#[derive(Default)]
pub(crate) struct Objects(BTreeMap<String, Box<dyn Object>>);

impl std::fmt::Debug for Objects {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_set().entries(self.0.keys()).finish()
    }
}

impl Objects {
    pub fn insert(&mut self, path: &str, object: Box<dyn Object>) {
        self.0.insert(path.to_owned(), object);
    }

    /// The answer to a call.
    pub fn answer(&mut self, message: &Message) -> Result<Vec<Value>, Refusal> {
        let path = message.path.as_deref().unwrap_or_default();
        let interface = message.interface.as_deref().unwrap_or_default();
        let member = message.member.as_deref().unwrap_or_default();
        let argument =
            |at: usize| message.body.get(at).and_then(Value::as_str).ok_or_else(|| Refusal::arguments(member));
        match (interface, member) {
            ("org.freedesktop.DBus.Peer", "Ping") => return Ok(vec![]),
            ("org.freedesktop.DBus.Introspectable", "Introspect") => {
                return self.introspect(path).map(|xml| vec![xml.into()]);
            }
            _ => {}
        }
        let object = self.0.get_mut(path).ok_or_else(|| no_object(path))?;
        match (interface, member) {
            ("org.freedesktop.DBus.Properties", "Get") => {
                let (of, name) = (argument(0)?, argument(1)?);
                let found = object.properties(of).into_iter().find(|(property, _)| *property == name);
                found
                    .map(|(_, value)| vec![Value::variant(value)])
                    .ok_or_else(|| Refusal::standard("UnknownProperty", format!("no property {name} of {of}")))
            }
            ("org.freedesktop.DBus.Properties", "GetAll") => Ok(vec![Value::dict(object.properties(argument(0)?))]),
            ("org.freedesktop.DBus.Properties", "Set") => {
                Err(Refusal::standard("PropertyReadOnly", "the properties are only read".into()))
            }
            _ => object.call(interface, member, &message.body),
        }
    }

    /// What is at `path`: the object's interfaces and the next steps to objects below it.
    fn introspect(&self, path: &str) -> Result<String, Refusal> {
        let below = if path == "/" { "/".to_owned() } else { format!("{path}/") };
        let children: BTreeSet<&str> = self
            .0
            .keys()
            .filter_map(|other| other.strip_prefix(&below)?.split('/').next())
            .filter(|child| !child.is_empty())
            .collect();
        let object = self.0.get(path);
        if object.is_none() && children.is_empty() {
            return Err(no_object(path));
        }
        let mut xml = String::from(
            "<!DOCTYPE node PUBLIC \"-//freedesktop//DTD D-BUS Object Introspection 1.0//EN\" \
             \"http://www.freedesktop.org/standards/dbus/1.0/introspect.dtd\">\n<node>\n",
        );
        if let Some(object) = object {
            xml.push_str(STANDARD);
            xml.push_str(&object.introspection());
        }
        for child in children {
            xml.push_str(&format!("<node name=\"{child}\"/>\n"));
        }
        xml.push_str("</node>\n");
        Ok(xml)
    }
}

fn no_object(path: &str) -> Refusal {
    Refusal::standard("UnknownObject", format!("no object at {path}"))
}

/// The interfaces every object has.
const STANDARD: &str = r#"<interface name="org.freedesktop.DBus.Peer"><method name="Ping"/></interface>
<interface name="org.freedesktop.DBus.Introspectable">
<method name="Introspect"><arg name="xml" type="s" direction="out"/></method>
</interface>
<interface name="org.freedesktop.DBus.Properties">
<method name="Get"><arg name="interface" type="s" direction="in"/><arg name="name" type="s" direction="in"/><arg name="value" type="v" direction="out"/></method>
<method name="GetAll"><arg name="interface" type="s" direction="in"/><arg name="values" type="a{sv}" direction="out"/></method>
<method name="Set"><arg name="interface" type="s" direction="in"/><arg name="name" type="s" direction="in"/><arg name="value" type="v" direction="in"/></method>
<signal name="PropertiesChanged"><arg name="interface" type="s"/><arg name="changed" type="a{sv}"/><arg name="invalidated" type="as"/></signal>
</interface>
"#;

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::{Call, Kind};

    /// Adds up what it is sent.
    pub struct Sum(pub u32);

    impl Object for Sum {
        fn introspection(&self) -> String {
            "<interface name=\"org.example.Sum\"><method name=\"Add\"/></interface>\n".into()
        }

        fn properties(&self, interface: &str) -> Vec<(&'static str, Value)> {
            if interface == "org.example.Sum" { vec![("Total", self.0.into())] } else { vec![] }
        }

        fn call(&mut self, interface: &str, member: &str, body: &[Value]) -> Result<Vec<Value>, Refusal> {
            match (interface, member) {
                ("org.example.Sum", "Add") => {
                    self.0 += body.first().and_then(Value::as_u32).ok_or_else(|| Refusal::arguments(member))?;
                    Ok(vec![self.0.into()])
                }
                _ => Err(Refusal::no_method(interface, member)),
            }
        }
    }

    fn ask(
        objects: &mut Objects,
        path: &str,
        interface: &str,
        member: &str,
        body: Vec<Value>,
    ) -> Result<Vec<Value>, Refusal> {
        let message = Message::from(&Call { destination: ":1.1", path, interface, member, body });
        assert_eq!(message.kind, Kind::Call);
        objects.answer(&message)
    }

    #[test]
    fn what_an_object_answers() {
        const PROPERTIES: &str = "org.freedesktop.DBus.Properties";
        const INTROSPECT: &str = "org.freedesktop.DBus.Introspectable";
        let mut objects = Objects::default();
        objects.insert("/org/example/Sum", Box::new(Sum(1)));
        let path = "/org/example/Sum";
        assert_eq!(ask(&mut objects, path, "org.example.Sum", "Add", vec![2u32.into()]), Ok(vec![3u32.into()]));
        let refused =
            |answer: Result<Vec<Value>, Refusal>| answer.unwrap_err().name.rsplit('.').next().unwrap().to_owned();
        assert_eq!(refused(ask(&mut objects, path, "org.example.Sum", "Add", vec![])), "InvalidArgs");
        assert_eq!(refused(ask(&mut objects, path, "org.example.Sum", "Take", vec![])), "UnknownMethod");
        assert_eq!(refused(ask(&mut objects, "/", "org.example.Sum", "Add", vec![])), "UnknownObject");
        let get = |name: &str| vec!["org.example.Sum".into(), name.into()];
        assert_eq!(ask(&mut objects, path, PROPERTIES, "Get", get("Total")), Ok(vec![Value::variant(3u32)]));
        assert_eq!(refused(ask(&mut objects, path, PROPERTIES, "Get", get("Mean"))), "UnknownProperty");
        assert_eq!(refused(ask(&mut objects, path, PROPERTIES, "Set", get("Total"))), "PropertyReadOnly");
        let all = ask(&mut objects, path, PROPERTIES, "GetAll", vec!["org.example.Sum".into()]).unwrap();
        assert_eq!(all[0].get("Total").and_then(Value::as_u32), Some(3));
        let xml = |answer: Result<Vec<Value>, Refusal>| answer.unwrap()[0].as_str().unwrap().to_owned();
        assert!(xml(ask(&mut objects, "/", INTROSPECT, "Introspect", vec![])).contains("<node name=\"org\"/>"));
        assert!(xml(ask(&mut objects, "/org", INTROSPECT, "Introspect", vec![])).contains("<node name=\"example\"/>"));
        assert!(xml(ask(&mut objects, path, INTROSPECT, "Introspect", vec![])).contains("org.example.Sum"));
        assert_eq!(refused(ask(&mut objects, "/or", INTROSPECT, "Introspect", vec![])), "UnknownObject");
    }
}
