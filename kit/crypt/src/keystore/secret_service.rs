// SPDX-License-Identifier: MIT
//! The part of the Secret Service API (draft 0.2) the system's key store needs ([`super`]), on the kit's D-Bus client:
//! sessions, searching, unlocking with prompts, reading, creating and deleting items.
//!
//! Secrets travel with the algorithm `plain`, which the API allows: the session bus is local to the user, and anyone
//! who can read it can ask the store for the secret as well.

use std::collections::BTreeMap;
use std::time::Duration;

use kernoid_dbus::{Bus, Call, Value};

use super::{Error, Result};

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
    pub fn open() -> Result<Secrets> {
        let mut bus = Bus::session().map_err(failed)?;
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
        let session = reply.get(1).and_then(Value::as_str).ok_or_else(|| other("no session"))?.to_owned();
        Ok(Secrets { bus, session })
    }

    /// Whether there is an item with `attributes`, locked or not. Nothing is unlocked for it: the person is not asked.
    pub fn has(&mut self, attributes: &BTreeMap<String, String>) -> Result<bool> {
        let (unlocked, locked) = self.search(attributes)?;
        Ok(!unlocked.is_empty() || !locked.is_empty())
    }

    /// The secret of the item with `attributes`, if there is one. The person may be asked to unlock it.
    pub fn get(&mut self, attributes: &BTreeMap<String, String>) -> Result<Option<Vec<u8>>> {
        let (unlocked, locked) = self.search(attributes)?;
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
        let Some(Value::Struct(secret)) = reply.first() else { return Err(other("no secret in the answer")) };
        secret.get(2).and_then(Value::to_bytes).map(Some).ok_or_else(|| other("no secret in the answer"))
    }

    /// Keeps `secret` in an item with `label` and `attributes`, replacing one with the same attributes: in the default
    /// collection, or in the first there is if none is the default. One that lasts only as long as the login (the alias
    /// `session`) is none to keep a secret in.
    pub fn set(&mut self, label: &str, attributes: &BTreeMap<String, String>, secret: &[u8]) -> Result<()> {
        let collection = match self.alias("default")? {
            Some(collection) => collection,
            None => {
                let session = self.alias("session")?;
                let all = self.collections()?;
                let first = all.into_iter().find(|path| Some(path) != session.as_ref());
                first.ok_or_else(|| Error::Unreachable("no collection to keep a secret in".into()))?
            }
        };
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
    pub fn delete(&mut self, attributes: &BTreeMap<String, String>) -> Result<()> {
        let (unlocked, locked) = self.search(attributes)?;
        for item in unlocked.into_iter().chain(locked) {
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

    /// The items with `attributes`: the unlocked ones, and the locked.
    fn search(&mut self, attributes: &BTreeMap<String, String>) -> Result<(Vec<String>, Vec<String>)> {
        let reply = self.service("SearchItems", vec![Value::string_dict(attributes)])?;
        Ok((paths(reply.first()), paths(reply.get(1))))
    }

    /// The collection an alias names.
    fn alias(&mut self, name: &str) -> Result<Option<String>> {
        let reply = self.service("ReadAlias", vec![Value::Str(name.into())])?;
        Ok(reply.first().and_then(Value::as_str).filter(|path| *path != "/").map(str::to_owned))
    }

    fn collections(&mut self) -> Result<Vec<String>> {
        let reply = call(
            &mut self.bus,
            &Call {
                destination: SECRETS,
                path: SERVICE_PATH,
                interface: "org.freedesktop.DBus.Properties",
                member: "Get",
                body: vec![Value::Str(SERVICE.into()), Value::Str("Collections".into())],
            },
        )?;
        Ok(match reply.first() {
            Some(Value::Variant(all)) => paths(Some(all)),
            all => paths(all),
        })
    }

    fn service(&mut self, member: &str, body: Vec<Value>) -> Result<Vec<Value>> {
        call(&mut self.bus, &Call { destination: SECRETS, path: SERVICE_PATH, interface: SERVICE, member, body })
    }

    /// Unlocks an item or a collection – through a prompt of the desktop when the service asks for one.
    fn unlock(&mut self, path: &str) -> Result<()> {
        let reply = self.service("Unlock", vec![Value::Array("o".into(), vec![Value::Path(path.into())])])?;
        match reply.get(1).and_then(Value::as_str) {
            Some(prompt) if prompt != "/" => self.prompt(prompt),
            _ => Ok(()),
        }
    }

    fn prompt(&mut self, prompt: &str) -> Result<()> {
        let rule =
            format!("type='signal',interface='org.freedesktop.Secret.Prompt',member='Completed',path='{prompt}'");
        self.bus.add_match(&rule).map_err(failed)?;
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
        let completed = self.bus.signal(prompt, "Completed", PROMPT_TIME).map_err(|error| match error {
            kernoid_dbus::Error::Time => Error::Refused("the key store stayed locked: nobody answered".into()),
            error => failed(error),
        })?;
        if completed.body.first().and_then(Value::as_bool) == Some(true) {
            return Err(Error::Refused("the key store stayed locked".into()));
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

fn call(bus: &mut Bus, method: &Call) -> Result<Vec<Value>> {
    bus.call(method).map_err(failed)
}

fn other(text: &str) -> Error {
    Error::Other(text.into())
}

fn paths(value: Option<&Value>) -> Vec<String> {
    let all = value.and_then(Value::as_array).unwrap_or_default();
    all.iter().filter_map(Value::as_str).map(str::to_owned).collect()
}

/// What an error of the bus, or of the service, comes to.
fn failed(error: kernoid_dbus::Error) -> Error {
    use kernoid_dbus::Error as Bus;
    let kind = match &error {
        Bus::Unreachable(_) | Bus::Io(_) | Bus::Time | Bus::Login(_) => Error::Unreachable,
        Bus::Refused { name, .. } => match name.strip_prefix("org.freedesktop.").unwrap_or(name) {
            "DBus.Error.ServiceUnknown"
            | "DBus.Error.NameHasNoOwner"
            | "DBus.Error.NoReply"
            | "DBus.Error.Disconnected"
            | "DBus.Error.NoServer"
            | "systemd1.NoSuchUnit" => Error::Unreachable,
            name if name.starts_with("DBus.Error.Spawn.") => Error::Unreachable,
            "Secret.Error.IsLocked" | "DBus.Error.AccessDenied" => Error::Refused,
            _ => Error::Other,
        },
        _ => Error::Other,
    };
    kind(error.to_string())
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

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
        assert!(secrets.has(&attributes).unwrap());
        secrets.set("kernoid test", &attributes, b"second").unwrap();
        drop(secrets);
        let mut secrets = Secrets::open().unwrap();
        assert_eq!(secrets.get(&attributes).unwrap().as_deref(), Some(b"second".as_slice()));
        let other = BTreeMap::from([("service".to_owned(), "kernoid none".to_owned())]);
        assert_eq!(secrets.get(&other).unwrap(), None);
        assert!(!secrets.has(&other).unwrap());
        secrets.delete(&attributes).unwrap();
        assert_eq!(secrets.get(&attributes).unwrap(), None);
        secrets.delete(&attributes).unwrap();
    }

    /// A Secret Service that keeps its one secret locked until its prompt is answered.
    struct Locked {
        sender: kernoid_dbus::Sender,
        dismissed: bool,
        /// Its collections; none is the default.
        collections: &'static [&'static str],
        /// What was called, and where.
        calls: Arc<Mutex<Vec<String>>>,
    }

    fn objects(paths: &[&str]) -> Value {
        Value::Array("o".into(), paths.iter().map(|path| Value::Path((*path).into())).collect())
    }

    impl kernoid_dbus::Object for Locked {
        fn introspection(&self) -> String {
            String::new()
        }

        fn properties(&self, _: &str) -> Vec<(&'static str, Value)> {
            vec![("Collections", objects(self.collections))]
        }

        fn call(
            &mut self,
            _: &str,
            member: &str,
            body: &[Value],
        ) -> std::result::Result<Vec<Value>, kernoid_dbus::Refusal> {
            self.calls.lock().unwrap().push(member.to_owned());
            let session = || Value::Path("/session".into());
            Ok(match member {
                "OpenSession" => vec![Value::variant(""), session()],
                "SearchItems" => vec![objects(&[]), objects(&[SERVICE_PATH])],
                "Unlock" => vec![objects(&[]), Value::Path(SERVICE_PATH.into())],
                "ReadAlias" => {
                    let session = body.first().and_then(Value::as_str) == Some("session");
                    vec![Value::Path(if session { SESSION } else { "/" }.into())]
                }
                "Prompt" => {
                    // Before the reply: the client keeps it until it asks.
                    let body = vec![Value::Bool(self.dismissed), Value::variant("")];
                    self.sender.emit(SERVICE_PATH, "org.freedesktop.Secret.Prompt", "Completed", body).unwrap();
                    vec![]
                }
                "GetSecret" => {
                    vec![Value::Struct(vec![session(), Value::bytes(&[]), Value::bytes(b"key"), "text/plain".into()])]
                }
                "CreateItem" => vec![Value::Path("/item".into()), Value::Path("/".into())],
                _ => vec![],
            })
        }
    }

    const SESSION: &str = "/org/freedesktop/secrets/collection/session";

    /// What `ask` makes of a service with `collections`, and what it called.
    fn asked<T>(
        dismissed: bool,
        collections: &'static [&'static str],
        ask: impl FnOnce(&mut Secrets) -> Result<T>,
    ) -> (Result<T>, Vec<String>) {
        let mut bus = Bus::session().unwrap();
        bus.request_name(SECRETS).unwrap();
        let (sender, calls) = (bus.sender(), Arc::default());
        let object = || Locked { sender: sender.clone(), dismissed, collections, calls: Arc::clone(&calls) };
        bus.serve(SERVICE_PATH, object());
        // The collection that is to be taken.
        bus.serve("/lasting", object());
        let service = std::thread::spawn(move || while bus.next_signal(None).is_ok() {});
        let result = ask(&mut Secrets::open().unwrap());
        sender.close();
        service.join().unwrap();
        let calls = calls.lock().unwrap().clone();
        (result, calls)
    }

    /// A service that is locked, has no default collection, or is not there, on a session bus without another Secret
    /// Service – run with `KERNOID_TEST_SESSION_BUS=1`, e.g. `dbus-run-session -- cargo test`. One test, since the name
    /// on the bus is one.
    #[test]
    fn a_locked_secret() {
        if std::env::var_os("KERNOID_TEST_SESSION_BUS").is_none() {
            return;
        }
        let mut bus = Bus::session().unwrap();
        if bus.request_name(SECRETS).is_err() {
            return;
        }
        drop(bus);
        let any = BTreeMap::new();
        assert_eq!(asked(false, &[], |secrets| secrets.get(&any)).0, Ok(Some(b"key".to_vec())));
        let locked = Error::Refused("the key store stayed locked".into());
        assert_eq!(asked(true, &[], |secrets| secrets.get(&any)).0, Err(locked.clone()));
        // Asking whether it is there unlocks nothing.
        let (there, calls) = asked(true, &[], |secrets| secrets.has(&any));
        assert_eq!(there, Ok(true));
        assert!(!calls.iter().any(|call| ["Unlock", "Prompt", "GetSecret"].contains(&call.as_str())), "{calls:?}");
        // Without a default collection the first that lasts, unlocked like any other.
        let set = |secrets: &mut Secrets| secrets.set("label", &BTreeMap::new(), b"key");
        let (kept, calls) = asked(false, &[SESSION, "/lasting", "/other"], set);
        assert_eq!(kept, Ok(()));
        assert!(calls.contains(&"Unlock".into()) && calls.contains(&"CreateItem".into()), "{calls:?}");
        assert_eq!(asked(true, &["/lasting"], set).0, Err(locked));
        assert!(matches!(asked(false, &[SESSION], set).0, Err(Error::Unreachable(_))));
        // No service – unless the bus starts one that is installed.
        if let Err(error) = Secrets::open() {
            assert!(matches!(error, Error::Unreachable(_)), "{error:?}");
        }
    }

    #[test]
    fn kinds_of_errors() {
        let refused = |name: &str| failed(kernoid_dbus::Error::Refused { name: name.into(), detail: "why".into() });
        for name in ["org.freedesktop.DBus.Error.ServiceUnknown", "org.freedesktop.DBus.Error.Spawn.ExecFailed"] {
            assert_eq!(refused(name), Error::Unreachable(format!("{name}: why")));
        }
        assert!(matches!(refused("org.freedesktop.Secret.Error.IsLocked"), Error::Refused(_)));
        assert!(matches!(refused("org.freedesktop.Secret.Error.NoSuchObject"), Error::Other(_)));
        assert!(matches!(failed(kernoid_dbus::Error::Time), Error::Unreachable(_)));
        assert!(matches!(failed(kernoid_dbus::Error::Malformed("x".into())), Error::Other(_)));
    }
}
