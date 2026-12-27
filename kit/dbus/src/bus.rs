// SPDX-License-Identifier: MIT
//! The connection to the session bus (D-Bus Specification, "Authentication Protocol" and "Message Bus Specification").

use std::collections::VecDeque;
use std::io::{ErrorKind, Read, Write};
use std::net::Shutdown;
use std::os::unix::net::UnixStream;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use crate::object::{Object, Objects, Refusal};
use crate::{Call, Error, Kind, Message, Value, decode, encode, message_length};

/// How long a call may take to be answered.
const ANSWER_TIME: Duration = Duration::from_secs(30);

/// How many signals are kept that came while waiting for something else.
const KEPT_SIGNALS: usize = 64;

const BUS: &str = "org.freedesktop.DBus";
const BUS_PATH: &str = "/org/freedesktop/DBus";

/// A connection to the session bus. It blocks; what others ask of its objects ([`Bus::serve`]) is answered while it
/// waits: for the reply to a call, or for a signal.
#[derive(Debug)]
pub struct Bus {
    stream: UnixStream,
    sender: Sender,
    /// The unique name the bus gave this connection.
    name: String,
    /// Bytes read that are not a whole message yet.
    received: Vec<u8>,
    /// Signals that came while waiting for a reply.
    signals: VecDeque<Message>,
    objects: Objects,
}

/// Sends on a connection from any thread, and ends it.
#[derive(Debug, Clone)]
pub struct Sender(Arc<Mutex<Outgoing>>);

#[derive(Debug)]
struct Outgoing {
    stream: UnixStream,
    serial: u32,
}

impl Sender {
    /// Sends a message under the connection's next serial number, which it returns.
    fn send(&self, mut message: Message) -> Result<u32, Error> {
        let mut outgoing = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        // Zero is no serial number.
        outgoing.serial = outgoing.serial.checked_add(1).unwrap_or(1);
        message.serial = outgoing.serial;
        outgoing.stream.write_all(&encode(&message))?;
        Ok(message.serial)
    }

    /// Emits a signal from an object of this connection.
    pub fn emit(&self, path: &str, interface: &str, member: &str, body: Vec<Value>) -> Result<(), Error> {
        self.send(Message::signal(path, interface, member, body)).map(drop)
    }

    /// Ends the connection: what waits on it returns with an error.
    pub fn close(&self) {
        let _ = self.0.lock().unwrap_or_else(PoisonError::into_inner).stream.shutdown(Shutdown::Both);
    }
}

impl Bus {
    /// Connects to the session bus of `DBUS_SESSION_BUS_ADDRESS` and says hello.
    pub fn session() -> Result<Bus, Error> {
        let address = std::env::var("DBUS_SESSION_BUS_ADDRESS")
            .map_err(|_| Error::Unreachable("no session bus (DBUS_SESSION_BUS_ADDRESS)".into()))?;
        Bus::connect(&address)
    }

    /// Connects to the bus at an address as in `DBUS_SESSION_BUS_ADDRESS` (`unix:path=…`) and says hello.
    pub fn connect(address: &str) -> Result<Bus, Error> {
        let stream = connect(address)?;
        let sender = Sender(Arc::new(Mutex::new(Outgoing { stream: stream.try_clone()?, serial: 0 })));
        let mut bus = Bus {
            stream,
            sender,
            name: String::new(),
            received: Vec::new(),
            signals: VecDeque::new(),
            objects: Objects::default(),
        };
        bus.authenticate()?;
        let reply = bus.of_bus("Hello", vec![])?;
        bus.name = reply.first().and_then(Value::as_str).unwrap_or_default().to_owned();
        Ok(bus)
    }

    fn authenticate(&mut self) -> Result<(), Error> {
        let uid = user_id()?;
        let hex: String = uid.to_string().bytes().map(|b| format!("{b:02x}")).collect();
        self.stream.write_all(format!("\0AUTH EXTERNAL {hex}\r\n").as_bytes())?;
        let deadline = Instant::now() + ANSWER_TIME;
        // A line of the authentication is short; a longer one is not a bus.
        while !self.received.contains(&b'\n') && self.received.len() < 512 {
            self.read(Some(deadline))?;
        }
        let end = self.received.iter().position(|b| *b == b'\n').map_or(self.received.len(), |at| at + 1);
        let line: Vec<u8> = self.received.drain(..end).collect();
        if !line.starts_with(b"OK ") {
            return Err(Error::Login(String::from_utf8_lossy(&line).trim().to_owned()));
        }
        Ok(self.stream.write_all(b"BEGIN\r\n")?)
    }

    /// The unique name of this connection (`:1.42`).
    pub fn name(&self) -> &str {
        &self.name
    }

    /// What sends signals from other threads and ends the connection.
    pub fn sender(&self) -> Sender {
        self.sender.clone()
    }

    /// Calls a method and returns its reply's values; an error reply is [`Error::Refused`].
    pub fn call(&mut self, call: &Call) -> Result<Vec<Value>, Error> {
        let serial = self.sender.send(Message::from(call))?;
        let deadline = Instant::now() + ANSWER_TIME;
        loop {
            let message = self.receive(Some(deadline))?;
            match message.kind {
                Kind::Return if message.reply_serial == Some(serial) => return Ok(message.body),
                Kind::Error if message.reply_serial == Some(serial) => {
                    let detail = message.body.first().and_then(Value::as_str).unwrap_or_default().to_owned();
                    return Err(Error::Refused { name: message.error.unwrap_or_default(), detail });
                }
                // Kept for `signal`, a few at most: others (NameAcquired) are of no use here.
                Kind::Signal if self.signals.len() < KEPT_SIGNALS => self.signals.push_back(message),
                _ => {}
            }
        }
    }

    /// Calls a method of the bus itself.
    fn of_bus(&mut self, member: &str, body: Vec<Value>) -> Result<Vec<Value>, Error> {
        self.call(&Call { destination: BUS, path: BUS_PATH, interface: BUS, member, body })
    }

    /// Asks for the signals a match rule names (`type='signal',interface='…'`).
    pub fn add_match(&mut self, rule: &str) -> Result<(), Error> {
        self.of_bus("AddMatch", vec![rule.into()]).map(drop)
    }

    /// Takes a well-known name; [`Error::NameTaken`] when another program has it.
    pub fn request_name(&mut self, name: &str) -> Result<(), Error> {
        // DBUS_NAME_FLAG_DO_NOT_QUEUE; 1 is DBUS_REQUEST_NAME_REPLY_PRIMARY_OWNER, 4 …_ALREADY_OWNER.
        let reply = self.of_bus("RequestName", vec![name.into(), 4u32.into()])?;
        match reply.first().and_then(Value::as_u32) {
            Some(1 | 4) => Ok(()),
            _ => Err(Error::NameTaken(name.to_owned())),
        }
    }

    /// Whether a program has this name now.
    pub fn has_owner(&mut self, name: &str) -> Result<bool, Error> {
        let reply = self.of_bus("NameHasOwner", vec![name.into()])?;
        Ok(reply.first().and_then(Value::as_bool) == Some(true))
    }

    /// Offers an object at `path`, replacing one that is there.
    pub fn serve(&mut self, path: &str, object: impl Object + 'static) {
        self.objects.insert(path, Box::new(object));
    }

    /// Waits for a signal of `member` on `path`; others that come meanwhile are dropped.
    pub fn signal(&mut self, path: &str, member: &str, timeout: Duration) -> Result<Message, Error> {
        let wanted = |m: &Message| m.path.as_deref() == Some(path) && m.member.as_deref() == Some(member);
        if let Some(message) = self.signals.iter().position(wanted).and_then(|at| self.signals.remove(at)) {
            return Ok(message);
        }
        let deadline = Instant::now() + timeout;
        loop {
            let message = self.receive(Some(deadline))?;
            if message.kind == Kind::Signal && wanted(&message) {
                return Ok(message);
            }
        }
    }

    /// The next signal of any kind – without a time limit until one comes or the connection ends. A program with
    /// objects of its own waits here, on a thread of its own.
    pub fn next_signal(&mut self, timeout: Option<Duration>) -> Result<Message, Error> {
        if let Some(message) = self.signals.pop_front() {
            return Ok(message);
        }
        let deadline = timeout.map(|timeout| Instant::now() + timeout);
        loop {
            let message = self.receive(deadline)?;
            if message.kind == Kind::Signal {
                return Ok(message);
            }
        }
    }

    /// The next message; a call is answered from the objects first.
    fn receive(&mut self, deadline: Option<Instant>) -> Result<Message, Error> {
        loop {
            if let Some(start) = self.received.first_chunk::<16>() {
                let length = message_length(start)?;
                if self.received.len() >= length {
                    let message = decode(&self.received[..length]);
                    self.received.drain(..length);
                    let message = message?;
                    if message.kind == Kind::Call {
                        self.answer(&message)?;
                    }
                    return Ok(message);
                }
            }
            self.read(deadline)?;
        }
    }

    fn answer(&mut self, call: &Message) -> Result<(), Error> {
        let answer = self.objects.answer(call);
        if call.no_reply {
            return Ok(());
        }
        let mut reply = match answer {
            Ok(body) => Message { body, ..Message::new(Kind::Return) },
            Err(Refusal { name, detail }) => {
                Message { error: Some(name), body: vec![detail.into()], ..Message::new(Kind::Error) }
            }
        };
        reply.reply_serial = Some(call.serial);
        reply.destination.clone_from(&call.sender);
        self.sender.send(reply).map(drop)
    }

    /// Reads what there is, waiting until `deadline` for something. What came of a message is kept when time runs out.
    fn read(&mut self, deadline: Option<Instant>) -> Result<(), Error> {
        let mut chunk = [0u8; 8192];
        loop {
            let left = match deadline.map(|deadline| deadline.saturating_duration_since(Instant::now())) {
                Some(Duration::ZERO) => return Err(Error::Time),
                left => left,
            };
            self.stream.set_read_timeout(left)?;
            match self.stream.read(&mut chunk) {
                Ok(0) => return Err(std::io::Error::from(ErrorKind::UnexpectedEof).into()),
                Ok(n) => {
                    self.received.extend_from_slice(&chunk[..n]);
                    return Ok(());
                }
                Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut | ErrorKind::Interrupted) => {}
                Err(e) => return Err(e.into()),
            }
        }
    }
}

/// Connects to the first address of `addresses` this can reach: `unix:path=…`, or `unix:abstract=…` on Linux.
fn connect(addresses: &str) -> Result<UnixStream, Error> {
    let mut last = Error::Unreachable(format!("no address of the session bus to reach: {addresses}"));
    for address in addresses.split(';') {
        let Some(keys) = address.strip_prefix("unix:") else { continue };
        for pair in keys.split(',') {
            let (key, value) = pair.split_once('=').unwrap_or((pair, ""));
            let value = unescape(value);
            let stream = match key {
                "path" => {
                    use std::os::unix::ffi::OsStrExt;
                    UnixStream::connect(std::ffi::OsStr::from_bytes(&value))
                }
                #[cfg(any(target_os = "linux", target_os = "android"))]
                "abstract" => {
                    #[cfg(target_os = "android")]
                    use std::os::android::net::SocketAddrExt;
                    #[cfg(target_os = "linux")]
                    use std::os::linux::net::SocketAddrExt;
                    std::os::unix::net::SocketAddr::from_abstract_name(&value)
                        .and_then(|addr| UnixStream::connect_addr(&addr))
                }
                _ => continue,
            };
            match stream {
                Ok(stream) => return Ok(stream),
                Err(error) => last = error.into(),
            }
        }
    }
    Err(last)
}

/// A value of an address with its `%xx` escapes undone.
fn unescape(value: &str) -> Vec<u8> {
    kernoid_codec::percent::decode(value)
}

/// The user this process runs as: the owner of `/proc/self`, or of a file it makes.
fn user_id() -> Result<u32, Error> {
    use std::os::unix::fs::MetadataExt;
    if let Ok(meta) = std::fs::metadata("/proc/self") {
        return Ok(meta.uid());
    }
    let finding = |e: std::io::Error| Error::Unreachable(format!("finding the user: {e}"));
    let path = std::env::temp_dir().join(format!("kernoid-uid-{}", std::process::id()));
    let file = std::fs::File::create(&path).map_err(finding)?;
    let uid = file.metadata().map(|m| m.uid()).map_err(finding);
    let _ = std::fs::remove_file(&path);
    uid
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::object::tests::Sum;

    #[test]
    fn addresses() {
        assert_eq!(unescape("/run/user/1000/bus%2cx"), b"/run/user/1000/bus,x");
        assert!(connect("tcp:host=x,port=1").is_err());
    }

    /// Two connections on a real session bus: names, calls of an object, signals, time limits, the end – run where there
    /// is one with `KERNOID_TEST_SESSION_BUS=1`, e.g. `dbus-run-session -- cargo test -p kernoid-dbus`.
    #[test]
    fn against_a_session_bus() {
        if std::env::var_os("KERNOID_TEST_SESSION_BUS").is_none() {
            return;
        }
        let name = format!("dev.kernoid.Test{}", std::process::id());
        let path = "/dev/kernoid/Sum";
        let mut server = Bus::session().unwrap();
        server.request_name(&name).unwrap();
        server.serve(path, Sum(0));
        let sender = server.sender();
        let thread = std::thread::spawn(move || {
            loop {
                if let Err(error) = server.next_signal(None) {
                    return error;
                }
            }
        });

        let mut client = Bus::session().unwrap();
        assert!(client.name().starts_with(':'));
        assert!(client.has_owner(&name).unwrap() && !client.has_owner("dev.kernoid.Nobody").unwrap());
        assert!(matches!(client.request_name(&name), Err(Error::NameTaken(_))));
        let call = |member, body| Call { destination: &name, path, interface: "org.example.Sum", member, body };
        assert_eq!(client.call(&call("Add", vec![5u32.into()])).unwrap(), vec![Value::U32(5)]);
        assert_eq!(client.call(&call("Add", vec![6u32.into()])).unwrap(), vec![Value::U32(11)]);
        let refused = client.call(&call("Take", vec![])).unwrap_err();
        assert!(matches!(&refused, Error::Refused { name, .. } if name.ends_with(".UnknownMethod")), "{refused}");
        let nobody = client.call(&Call { destination: "dev.kernoid.Nobody", ..call("Add", vec![]) }).unwrap_err();
        assert!(matches!(&nobody, Error::Refused { name, .. } if name.ends_with(".ServiceUnknown")), "{nobody}");

        client.add_match("type='signal',interface='org.example.Sum'").unwrap();
        // Larger than one read, and it comes while the client waits for the reply to a call.
        let long = "x".repeat(100_000);
        sender.emit(path, "org.example.Sum", "Changed", vec![long.as_str().into()]).unwrap();
        client.call(&call("Add", vec![1u32.into()])).unwrap();
        let changed = client.signal(path, "Changed", Duration::from_secs(5)).unwrap();
        assert_eq!(changed.body, vec![Value::from(long)]);
        let start = Instant::now();
        assert!(matches!(client.signal(path, "Changed", Duration::from_millis(200)), Err(Error::Time)));
        assert!(start.elapsed() < Duration::from_secs(5));

        sender.close();
        assert!(matches!(thread.join().unwrap(), Error::Io(_)));
    }
}
