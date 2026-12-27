// SPDX-License-Identifier: MIT
//! The part of the Secret Service API (draft 0.2) the system's key store needs ([`super`]), on the kit's D-Bus client:
//! sessions, searching, unlocking with prompts, reading, creating and deleting items.
//!
//! Secrets travel with the algorithm `plain`, which the API allows: the session bus is local to the user, and anyone
//! who can read it can ask the store for the secret as well.

use std::collections::BTreeMap;
use std::time::Duration;

use kernoid_dbus::{Bus, Call, Value};

const SECRETS: &str = "org.freedesktop.secrets";
const SERVICE_PATH: &str = "/org/freedesktop/secrets";
const SERVICE: &str = "org.freedesktop.Secret.Service";

/// How long a prompt to unlock may take the user.
const PROMPT_TIME: Duration = Duration::from_secs(300);

/// A session with the Secret Service.
#[derive(Debug)]
pub struct Secrets {
    bus: Bus,
    session: String,
}

impl Secrets {
    pub fn open() -> Result<Secrets, String> {
        let mut bus = Bus::session().map_err(text)?;
        let reply = call(
            &mut bus,
            &Call {
                destination: SECRETS,
                path: SERVICE_PATH,
                interface: SERVICE,
                member: "OpenSession",
                body: vec![Value::Str("plain".into()), Value::Variant(Box::new(Value::Str(String::new())))],
            },
        )?;
        let session = reply.get(1).and_then(Value::as_str).ok_or("no session from the Secret Service")?.to_owned();
        Ok(Secrets { bus, session })
    }

    /// The secret of the item with `attributes`, if there is one.
    pub fn get(&mut self, attributes: &BTreeMap<String, String>) -> Result<Option<Vec<u8>>, String> {
        let reply = self.service("SearchItems", vec![Value::string_dict(attributes)])?;
        let paths = |value: Option<&Value>| -> Vec<String> {
            value
                .and_then(Value::as_array)
                .unwrap_or_default()
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_owned)
                .collect()
        };
        let (unlocked, locked) = (paths(reply.first()), paths(reply.get(1)));
        let item = match (unlocked.into_iter().next(), locked.into_iter().next()) {
            (Some(item), _) => item,
            (None, Some(item)) => {
                self.unlock(&item)?;
                item
            }
            (None, None) => return Ok(None),
        };
        let reply = call(
            &mut self.bus,
            &Call {
                destination: SECRETS,
                path: &item,
                interface: "org.freedesktop.Secret.Item",
                member: "GetSecret",
                body: vec![Value::Path(self.session.clone())],
            },
        )?;
        let Some(Value::Struct(secret)) = reply.first() else { return Err("no secret in the answer".into()) };
        secret.get(2).and_then(Value::to_bytes).map(Some).ok_or_else(|| "no secret in the answer".into())
    }

    /// Keeps `secret` in an item with `label` and `attributes` in the default collection, replacing one with the same
    /// attributes.
    pub fn set(&mut self, label: &str, attributes: &BTreeMap<String, String>, secret: &[u8]) -> Result<(), String> {
        let reply = self.service("ReadAlias", vec![Value::Str("default".into())])?;
        let collection = reply.first().and_then(Value::as_str).unwrap_or("/").to_owned();
        if collection == "/" {
            return Err("the Secret Service has no default collection".into());
        }
        self.unlock(&collection)?;
        let property = |name: &str, value: Value| {
            Value::Entry(Box::new(Value::Str(name.into())), Box::new(Value::Variant(Box::new(value))))
        };
        let properties = Value::Array(
            "{sv}".into(),
            vec![
                property("org.freedesktop.Secret.Item.Label", Value::Str(label.into())),
                property("org.freedesktop.Secret.Item.Attributes", Value::string_dict(attributes)),
            ],
        );
        let secret = Value::Struct(vec![
            Value::Path(self.session.clone()),
            Value::bytes(&[]),
            Value::bytes(secret),
            Value::Str("text/plain".into()),
        ]);
        let reply = call(
            &mut self.bus,
            &Call {
                destination: SECRETS,
                path: &collection,
                interface: "org.freedesktop.Secret.Collection",
                member: "CreateItem",
                body: vec![properties, secret, Value::Bool(true)],
            },
        )?;
        match reply.get(1).and_then(Value::as_str) {
            Some(prompt) if prompt != "/" => self.prompt(prompt),
            _ => Ok(()),
        }
    }

    /// Deletes the items with `attributes` – none is no error.
    pub fn delete(&mut self, attributes: &BTreeMap<String, String>) -> Result<(), String> {
        let reply = self.service("SearchItems", vec![Value::string_dict(attributes)])?;
        let items: Vec<String> = reply
            .iter()
            .take(2)
            .flat_map(|paths| paths.as_array().unwrap_or_default())
            .filter_map(Value::as_str)
            .map(str::to_owned)
            .collect();
        for item in items {
            let reply = call(
                &mut self.bus,
                &Call {
                    destination: SECRETS,
                    path: &item,
                    interface: "org.freedesktop.Secret.Item",
                    member: "Delete",
                    body: vec![],
                },
            )?;
            match reply.first().and_then(Value::as_str) {
                Some(prompt) if prompt != "/" => self.prompt(prompt)?,
                _ => {}
            }
        }
        Ok(())
    }

    fn service(&mut self, member: &str, body: Vec<Value>) -> Result<Vec<Value>, String> {
        call(&mut self.bus, &Call { destination: SECRETS, path: SERVICE_PATH, interface: SERVICE, member, body })
    }

    /// Unlocks an item or a collection – through a prompt of the desktop when the service asks for one.
    fn unlock(&mut self, path: &str) -> Result<(), String> {
        let reply = self.service("Unlock", vec![Value::Array("o".into(), vec![Value::Path(path.into())])])?;
        match reply.get(1).and_then(Value::as_str) {
            Some(prompt) if prompt != "/" => self.prompt(prompt),
            _ => Ok(()),
        }
    }

    fn prompt(&mut self, prompt: &str) -> Result<(), String> {
        let rule =
            format!("type='signal',interface='org.freedesktop.Secret.Prompt',member='Completed',path='{prompt}'");
        self.bus.add_match(&rule).map_err(text)?;
        call(
            &mut self.bus,
            &Call {
                destination: SECRETS,
                path: prompt,
                interface: "org.freedesktop.Secret.Prompt",
                member: "Prompt",
                body: vec![Value::Str(String::new())],
            },
        )?;
        let completed = self.bus.signal(prompt, "Completed", PROMPT_TIME).map_err(text)?;
        if completed.body.first().and_then(Value::as_bool) == Some(true) {
            return Err("the key store stayed locked".into());
        }
        Ok(())
    }
}

impl Drop for Secrets {
    fn drop(&mut self) {
        let session = self.session.clone();
        let _ = call(
            &mut self.bus,
            &Call {
                destination: SECRETS,
                path: &session,
                interface: "org.freedesktop.Secret.Session",
                member: "Close",
                body: vec![],
            },
        );
    }
}

fn call(bus: &mut Bus, method: &Call) -> Result<Vec<Value>, String> {
    bus.call(method).map_err(text)
}

fn text(error: kernoid_dbus::Error) -> String {
    error.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Against a real Secret Service on the session bus – run where there is one with
    /// `KERNOID_TEST_SECRET_SERVICE=1`, e.g. in a container:
    /// `dbus-run-session -- sh -c 'echo pw | gnome-keyring-daemon --unlock --components=secrets; ./dbus-test'`.
    #[test]
    fn against_a_secret_service() {
        if std::env::var_os("KERNOID_TEST_SECRET_SERVICE").is_none() {
            return;
        }
        let attributes =
            BTreeMap::from([("service".to_owned(), "kernoid test".to_owned()), ("username".into(), "a@x".into())]);
        let mut secrets = Secrets::open().unwrap();
        secrets.set("kernoid test", &attributes, b"first").unwrap();
        assert_eq!(secrets.get(&attributes).unwrap().as_deref(), Some(b"first".as_slice()));
        secrets.set("kernoid test", &attributes, b"second").unwrap();
        drop(secrets);
        let mut secrets = Secrets::open().unwrap();
        assert_eq!(secrets.get(&attributes).unwrap().as_deref(), Some(b"second".as_slice()));
        let other = BTreeMap::from([("service".to_owned(), "kernoid none".to_owned())]);
        assert_eq!(secrets.get(&other).unwrap(), None);
        secrets.delete(&attributes).unwrap();
        assert_eq!(secrets.get(&attributes).unwrap(), None);
        secrets.delete(&attributes).unwrap();
    }

    /// A Secret Service that keeps its one secret locked until its prompt is answered.
    struct Locked {
        sender: kernoid_dbus::Sender,
        dismissed: bool,
    }

    impl kernoid_dbus::Object for Locked {
        fn introspection(&self) -> String {
            String::new()
        }

        fn call(&mut self, _: &str, member: &str, _: &[Value]) -> Result<Vec<Value>, kernoid_dbus::Refusal> {
            let paths =
                |paths: &[&str]| Value::Array("o".into(), paths.iter().map(|p| Value::Path((*p).into())).collect());
            let session = || Value::Path("/session".into());
            Ok(match member {
                "OpenSession" => vec![Value::variant(""), session()],
                "SearchItems" => vec![paths(&[]), paths(&["/org/freedesktop/secrets"])],
                "Unlock" => vec![paths(&[]), Value::Path(SERVICE_PATH.into())],
                "Prompt" => {
                    // Before the reply: the client keeps it until it asks.
                    let body = vec![Value::Bool(self.dismissed), Value::variant("")];
                    self.sender.emit(SERVICE_PATH, "org.freedesktop.Secret.Prompt", "Completed", body).unwrap();
                    vec![]
                }
                "GetSecret" => {
                    vec![Value::Struct(vec![session(), Value::bytes(&[]), Value::bytes(b"key"), "text/plain".into()])]
                }
                _ => vec![],
            })
        }
    }

    /// Unlocking through a prompt, on a session bus without another Secret Service – run with
    /// `KERNOID_TEST_SESSION_BUS=1`, e.g. `dbus-run-session -- cargo test`.
    #[test]
    fn a_locked_secret() {
        if std::env::var_os("KERNOID_TEST_SESSION_BUS").is_none() {
            return;
        }
        for dismissed in [false, true] {
            let mut bus = Bus::session().unwrap();
            if bus.request_name(SECRETS).is_err() {
                return;
            }
            let sender = bus.sender();
            bus.serve(SERVICE_PATH, Locked { sender: sender.clone(), dismissed });
            let service = std::thread::spawn(move || while bus.next_signal(None).is_ok() {});
            let secret = Secrets::open().unwrap().get(&BTreeMap::new());
            if dismissed {
                assert_eq!(secret, Err("the key store stayed locked".into()));
            } else {
                assert_eq!(secret, Ok(Some(b"key".to_vec())));
            }
            sender.close();
            service.join().unwrap();
        }
    }
}
