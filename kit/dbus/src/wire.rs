// SPDX-License-Identifier: MIT
//! Values and messages on the wire (D-Bus Specification, "Type System", "Marshaling" and "Message Protocol").

use std::collections::BTreeMap;

use crate::Error;

/// The largest message read (the specification allows 128 MiB).
const MAX_MESSAGE: usize = 16 * 1024 * 1024;

/// A value on the bus.
#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    Byte(u8),
    Bool(bool),
    I16(i16),
    U16(u16),
    I32(i32),
    U32(u32),
    I64(i64),
    U64(u64),
    F64(f64),
    Str(String),
    Path(String),
    Signature(String),
    /// An array with the signature of its elements (needed when it is empty).
    Array(String, Vec<Value>),
    Struct(Vec<Value>),
    /// A dictionary entry – only inside an array.
    Entry(Box<Value>, Box<Value>),
    Variant(Box<Value>),
}

impl From<&str> for Value {
    fn from(text: &str) -> Value {
        Value::Str(text.to_owned())
    }
}

impl From<String> for Value {
    fn from(text: String) -> Value {
        Value::Str(text)
    }
}

impl From<bool> for Value {
    fn from(value: bool) -> Value {
        Value::Bool(value)
    }
}

impl From<i32> for Value {
    fn from(value: i32) -> Value {
        Value::I32(value)
    }
}

impl From<u32> for Value {
    fn from(value: u32) -> Value {
        Value::U32(value)
    }
}

impl Value {
    /// The signature of this value.
    pub fn signature(&self) -> String {
        match self {
            Value::Byte(_) => "y".into(),
            Value::Bool(_) => "b".into(),
            Value::I16(_) => "n".into(),
            Value::U16(_) => "q".into(),
            Value::I32(_) => "i".into(),
            Value::U32(_) => "u".into(),
            Value::I64(_) => "x".into(),
            Value::U64(_) => "t".into(),
            Value::F64(_) => "d".into(),
            Value::Str(_) => "s".into(),
            Value::Path(_) => "o".into(),
            Value::Signature(_) => "g".into(),
            Value::Array(element, _) => format!("a{element}"),
            Value::Struct(fields) => format!("({})", fields.iter().map(Value::signature).collect::<String>()),
            Value::Entry(key, value) => format!("{{{}{}}}", key.signature(), value.signature()),
            Value::Variant(_) => "v".into(),
        }
    }

    /// The text of a string, an object path or a signature, also in a variant.
    pub fn as_str(&self) -> Option<&str> {
        match self {
            Value::Str(s) | Value::Path(s) | Value::Signature(s) => Some(s),
            Value::Variant(inner) => inner.as_str(),
            _ => None,
        }
    }

    /// The elements of an array, also in a variant.
    pub fn as_array(&self) -> Option<&[Value]> {
        match self {
            Value::Array(_, items) => Some(items),
            Value::Variant(inner) => inner.as_array(),
            _ => None,
        }
    }

    /// The fields of a structure, also in a variant.
    pub fn as_struct(&self) -> Option<&[Value]> {
        match self {
            Value::Struct(fields) => Some(fields),
            Value::Variant(inner) => inner.as_struct(),
            _ => None,
        }
    }

    pub fn as_bool(&self) -> Option<bool> {
        match self {
            Value::Bool(b) => Some(*b),
            Value::Variant(inner) => inner.as_bool(),
            _ => None,
        }
    }

    pub fn as_i32(&self) -> Option<i32> {
        match self {
            Value::I32(n) => Some(*n),
            Value::Variant(inner) => inner.as_i32(),
            _ => None,
        }
    }

    pub fn as_u32(&self) -> Option<u32> {
        match self {
            Value::U32(n) => Some(*n),
            Value::Variant(inner) => inner.as_u32(),
            _ => None,
        }
    }

    /// `value` in a variant.
    pub fn variant(value: impl Into<Value>) -> Value {
        Value::Variant(Box::new(value.into()))
    }

    /// Named values as `a{sv}`, the form of properties and options.
    pub fn dict<K: Into<String>>(entries: impl IntoIterator<Item = (K, Value)>) -> Value {
        let entry =
            |(key, value): (K, Value)| Value::Entry(Box::new(Value::Str(key.into())), Box::new(Value::variant(value)));
        Value::Array("{sv}".into(), entries.into_iter().map(entry).collect())
    }

    /// Strings by strings as `a{ss}`.
    pub fn string_dict(entries: &BTreeMap<String, String>) -> Value {
        Value::Array(
            "{ss}".into(),
            entries
                .iter()
                .map(|(k, v)| Value::Entry(Box::new(Value::Str(k.clone())), Box::new(Value::Str(v.clone()))))
                .collect(),
        )
    }

    /// Strings as `as`.
    pub fn strings<S: Into<String>>(texts: impl IntoIterator<Item = S>) -> Value {
        Value::Array("s".into(), texts.into_iter().map(|text| Value::Str(text.into())).collect())
    }

    /// Bytes as `ay`.
    pub fn bytes(bytes: &[u8]) -> Value {
        Value::Array("y".into(), bytes.iter().map(|b| Value::Byte(*b)).collect())
    }

    /// The bytes of an `ay`.
    pub fn to_bytes(&self) -> Option<Vec<u8>> {
        self.as_array()?.iter().map(|v| if let Value::Byte(b) = v { Some(*b) } else { None }).collect()
    }

    /// The value of `key` in a dictionary with strings as keys.
    pub fn get(&self, key: &str) -> Option<&Value> {
        self.as_array()?.iter().find_map(|entry| match entry {
            Value::Entry(name, value) if name.as_str() == Some(key) => Some(value.as_ref()),
            _ => None,
        })
    }
}

// ---- Writing ----------------------------------------------------------------------------------------------------

struct Writer {
    out: Vec<u8>,
}

impl Writer {
    fn pad(&mut self, alignment: usize) {
        while !self.out.len().is_multiple_of(alignment) {
            self.out.push(0);
        }
    }

    fn number<const N: usize>(&mut self, bytes: [u8; N]) {
        self.pad(N);
        self.out.extend_from_slice(&bytes);
    }

    /// A string; it cannot hold a zero – the bus would end the connection –, so that zeros are left out.
    fn string(&mut self, text: &str) {
        self.number([0; 4]);
        let start = self.out.len();
        self.out.extend(text.bytes().filter(|b| *b != 0));
        let length = (self.out.len() - start) as u32;
        self.out[start - 4..start].copy_from_slice(&length.to_le_bytes());
        self.out.push(0);
    }

    fn signature(&mut self, text: &str) {
        self.out.push(text.len() as u8);
        self.out.extend_from_slice(text.as_bytes());
        self.out.push(0);
    }

    fn value(&mut self, value: &Value) {
        match value {
            Value::Byte(b) => self.out.push(*b),
            Value::Bool(b) => self.number(u32::from(*b).to_le_bytes()),
            Value::I16(n) => self.number(n.to_le_bytes()),
            Value::U16(n) => self.number(n.to_le_bytes()),
            Value::I32(n) => self.number(n.to_le_bytes()),
            Value::U32(n) => self.number(n.to_le_bytes()),
            Value::I64(n) => self.number(n.to_le_bytes()),
            Value::U64(n) => self.number(n.to_le_bytes()),
            Value::F64(n) => self.number(n.to_le_bytes()),
            Value::Str(s) | Value::Path(s) => self.string(s),
            Value::Signature(s) => self.signature(s),
            Value::Array(element, items) => {
                self.number([0; 4]);
                let length_at = self.out.len() - 4;
                self.pad(alignment(element.as_bytes().first().copied().unwrap_or(b'y')));
                let start = self.out.len();
                for item in items {
                    self.value(item);
                }
                let length = (self.out.len() - start) as u32;
                self.out[length_at..length_at + 4].copy_from_slice(&length.to_le_bytes());
            }
            Value::Struct(fields) => {
                self.pad(8);
                for field in fields {
                    self.value(field);
                }
            }
            Value::Entry(key, value) => {
                self.pad(8);
                self.value(key);
                self.value(value);
            }
            Value::Variant(inner) => {
                self.signature(&inner.signature());
                self.value(inner);
            }
        }
    }
}

/// The alignment of a type by the first character of its signature.
fn alignment(code: u8) -> usize {
    match code {
        b'y' | b'g' | b'v' => 1,
        b'n' | b'q' => 2,
        b'x' | b't' | b'd' | b'(' | b'{' => 8,
        _ => 4,
    }
}

/// A method to call.
#[derive(Debug, Clone)]
pub struct Call<'a> {
    pub destination: &'a str,
    pub path: &'a str,
    pub interface: &'a str,
    pub member: &'a str,
    pub body: Vec<Value>,
}

/// What a message is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Call,
    Return,
    Error,
    Signal,
    /// A kind the specification does not have yet, which is to be ignored.
    Other(u8),
}

/// A message on the bus.
#[derive(Debug, Clone, PartialEq)]
pub struct Message {
    pub kind: Kind,
    /// The caller wants no reply.
    pub no_reply: bool,
    pub serial: u32,
    /// The call a reply or an error answers.
    pub reply_serial: Option<u32>,
    pub path: Option<String>,
    pub interface: Option<String>,
    pub member: Option<String>,
    /// The name of an error.
    pub error: Option<String>,
    pub destination: Option<String>,
    /// Who sent it, as the bus says.
    pub sender: Option<String>,
    pub body: Vec<Value>,
}

impl Message {
    pub(crate) fn new(kind: Kind) -> Message {
        Message {
            kind,
            no_reply: false,
            serial: 0,
            reply_serial: None,
            path: None,
            interface: None,
            member: None,
            error: None,
            destination: None,
            sender: None,
            body: Vec::new(),
        }
    }

    /// A signal from an object of one's own.
    pub fn signal(path: &str, interface: &str, member: &str, body: Vec<Value>) -> Message {
        Message {
            path: Some(path.into()),
            interface: Some(interface.into()),
            member: Some(member.into()),
            body,
            ..Message::new(Kind::Signal)
        }
    }
}

impl From<&Call<'_>> for Message {
    fn from(call: &Call) -> Message {
        Message {
            path: Some(call.path.into()),
            interface: Some(call.interface.into()),
            member: Some(call.member.into()),
            destination: Some(call.destination.into()),
            body: call.body.clone(),
            ..Message::new(Kind::Call)
        }
    }
}

/// The bytes of a message, little-endian.
pub fn encode(message: &Message) -> Vec<u8> {
    let mut body = Writer { out: Vec::new() };
    for value in &message.body {
        body.value(value);
    }
    let signature: String = message.body.iter().map(Value::signature).collect();
    let mut fields = Vec::new();
    let mut field = |code: u8, value: Option<Value>| {
        fields.extend(value.map(|value| Value::Struct(vec![Value::Byte(code), Value::variant(value)])));
    };
    let text = |text: &Option<String>| text.clone().map(Value::Str);
    field(1, message.path.clone().map(Value::Path));
    field(2, text(&message.interface));
    field(3, text(&message.member));
    field(4, text(&message.error));
    field(5, message.reply_serial.map(Value::U32));
    field(6, text(&message.destination));
    field(7, text(&message.sender));
    field(8, (!signature.is_empty()).then_some(Value::Signature(signature)));
    let kind = match message.kind {
        Kind::Call => 1,
        Kind::Return => 2,
        Kind::Error => 3,
        Kind::Signal => 4,
        Kind::Other(kind) => kind,
    };
    let mut out = Writer { out: vec![b'l', kind, u8::from(message.no_reply), 1] };
    out.number((body.out.len() as u32).to_le_bytes());
    out.number(message.serial.to_le_bytes());
    out.value(&Value::Array("(yv)".into(), fields));
    out.pad(8);
    out.out.extend_from_slice(&body.out);
    out.out
}

// ---- Reading ----------------------------------------------------------------------------------------------------

struct Reader<'a> {
    data: &'a [u8],
    at: usize,
    little: bool,
    /// Nesting of containers, bounded as the specification bounds it.
    depth: usize,
}

const CUT: &str = "a message cut short";

impl Reader<'_> {
    fn pad(&mut self, alignment: usize) -> Result<(), String> {
        let to = self.at.div_ceil(alignment) * alignment;
        if to > self.data.len() {
            return Err(CUT.into());
        }
        self.at = to;
        Ok(())
    }

    fn take(&mut self, n: usize) -> Result<&[u8], String> {
        let end = self.at.checked_add(n).filter(|end| *end <= self.data.len()).ok_or(CUT)?;
        let bytes = &self.data[self.at..end];
        self.at = end;
        Ok(bytes)
    }

    /// The bytes of a number, turned to little-endian.
    fn number<const N: usize>(&mut self) -> Result<[u8; N], String> {
        self.pad(N)?;
        let mut bytes: [u8; N] = self.take(N)?.try_into().map_err(|_| CUT)?;
        if !self.little {
            bytes.reverse();
        }
        Ok(bytes)
    }

    fn u32(&mut self) -> Result<u32, String> {
        Ok(u32::from_le_bytes(self.number()?))
    }

    fn text(&mut self, len: usize) -> Result<String, String> {
        let bytes = self.take(len.checked_add(1).ok_or(CUT)?)?;
        String::from_utf8(bytes[..len].to_vec()).map_err(|_| "a string that is not UTF-8".into())
    }

    fn signature(&mut self) -> Result<String, String> {
        let len = usize::from(self.take(1)?[0]);
        let signature = self.text(len)?;
        if signature.is_ascii() { Ok(signature) } else { Err("a signature that is not ASCII".into()) }
    }

    /// One value of the complete type at the start of `signature`; returns it and the rest of the signature.
    fn value<'s>(&mut self, signature: &'s str) -> Result<(Value, &'s str), String> {
        let code = *signature.as_bytes().first().ok_or("an empty signature")?;
        let rest = &signature[1..];
        let value = match code {
            b'y' => Value::Byte(self.take(1)?[0]),
            b'b' => Value::Bool(self.u32()? != 0),
            b'n' => Value::I16(i16::from_le_bytes(self.number()?)),
            b'q' => Value::U16(u16::from_le_bytes(self.number()?)),
            b'i' => Value::I32(i32::from_le_bytes(self.number()?)),
            b'u' => Value::U32(self.u32()?),
            b'x' => Value::I64(i64::from_le_bytes(self.number()?)),
            b't' => Value::U64(u64::from_le_bytes(self.number()?)),
            b'd' => Value::F64(f64::from_le_bytes(self.number()?)),
            b's' | b'o' => {
                let len = self.u32()? as usize;
                let text = self.text(len)?;
                if code == b's' { Value::Str(text) } else { Value::Path(text) }
            }
            b'g' => Value::Signature(self.signature()?),
            b'v' => {
                let inner = self.signature()?;
                let value = self.nested(|reader| reader.value(&inner))?;
                if !value.1.is_empty() {
                    return Err("a variant of more than one type".into());
                }
                Value::Variant(Box::new(value.0))
            }
            b'a' => {
                let element_len = complete_type(rest)?;
                let element = &rest[..element_len];
                let length = self.u32()? as usize;
                self.pad(alignment(element.as_bytes()[0]))?;
                let end =
                    self.at.checked_add(length).filter(|end| *end <= self.data.len()).ok_or("an array too long")?;
                let mut items = Vec::new();
                self.nested(|reader| {
                    while reader.at < end {
                        items.push(reader.value(element)?.0);
                    }
                    Ok(())
                })?;
                if self.at != end {
                    return Err("an array of the wrong length".into());
                }
                return Ok((Value::Array(element.to_owned(), items), &rest[element_len..]));
            }
            b'(' | b'{' => {
                let len = complete_type(signature)?;
                let inner = &signature[1..len - 1];
                self.pad(8)?;
                let mut fields = Vec::new();
                self.nested(|reader| {
                    let mut inner = inner;
                    while !inner.is_empty() {
                        let (value, next) = reader.value(inner)?;
                        fields.push(value);
                        inner = next;
                    }
                    Ok(())
                })?;
                let value = if code == b'{' {
                    let mut fields = fields.into_iter();
                    match (fields.next(), fields.next(), fields.next()) {
                        (Some(key), Some(value), None) => Value::Entry(Box::new(key), Box::new(value)),
                        _ => return Err("a dictionary entry not of two".into()),
                    }
                } else {
                    Value::Struct(fields)
                };
                return Ok((value, &signature[len..]));
            }
            other => return Err(format!("a type not read here: {}", other as char)),
        };
        Ok((value, rest))
    }

    fn nested<T>(&mut self, read: impl FnOnce(&mut Self) -> Result<T, String>) -> Result<T, String> {
        self.depth += 1;
        if self.depth > 64 {
            return Err("values nested too deep".into());
        }
        let result = read(self);
        self.depth -= 1;
        result
    }
}

/// The length of the complete type at the start of `signature`.
fn complete_type(signature: &str) -> Result<usize, String> {
    let bytes = signature.as_bytes();
    match bytes.first() {
        None => Err("an empty signature".into()),
        Some(b'a') => Ok(1 + complete_type(&signature[1..])?),
        Some(open @ (b'(' | b'{')) => {
            let close = if *open == b'(' { b')' } else { b'}' };
            let mut at = 1;
            while bytes.get(at) != Some(&close) {
                if at >= bytes.len() || at > 255 {
                    return Err("a signature not closed".into());
                }
                at += complete_type(&signature[at..])?;
            }
            // An empty structure takes no bytes: an array of them would never end.
            if at == 1 { Err("an empty structure".into()) } else { Ok(at + 1) }
        }
        Some(_) => Ok(1),
    }
}

/// The length of the message whose first 16 bytes are `start`.
pub fn message_length(start: &[u8; 16]) -> Result<usize, Error> {
    let little = match start[0] {
        b'l' => true,
        b'B' => false,
        _ => return Err(Error::Malformed("not a D-Bus message".into())),
    };
    let read = |at: usize| {
        let bytes: [u8; 4] = start[at..at + 4].try_into().unwrap_or_default();
        u64::from(if little { u32::from_le_bytes(bytes) } else { u32::from_be_bytes(bytes) })
    };
    let (body, fields) = (read(4), read(12));
    let total = (16 + fields).div_ceil(8) * 8 + body;
    usize::try_from(total)
        .ok()
        .filter(|total| *total <= MAX_MESSAGE)
        .ok_or_else(|| Error::Malformed("a message too large".into()))
}

/// Reads a whole message.
pub fn decode(data: &[u8]) -> Result<Message, Error> {
    read_message(data).map_err(Error::Malformed)
}

fn read_message(data: &[u8]) -> Result<Message, String> {
    let little = data.first() == Some(&b'l');
    let mut reader = Reader { data, at: 8, little, depth: 0 };
    let serial = reader.u32()?;
    let kind = match data[1] {
        1 => Kind::Call,
        2 => Kind::Return,
        3 => Kind::Error,
        4 => Kind::Signal,
        other => Kind::Other(other),
    };
    let (fields, _) = reader.value("a(yv)")?;
    let mut message = Message { serial, no_reply: data[2] & 1 != 0, ..Message::new(kind) };
    let mut signature = String::new();
    for field in fields.as_array().unwrap_or_default() {
        let Value::Struct(parts) = field else { continue };
        let (Some(Value::Byte(code)), Some(Value::Variant(value))) = (parts.first(), parts.get(1)) else { continue };
        match (code, value.as_ref()) {
            (1, Value::Path(p)) => message.path = Some(p.clone()),
            (2, Value::Str(s)) => message.interface = Some(s.clone()),
            (3, Value::Str(s)) => message.member = Some(s.clone()),
            (4, Value::Str(s)) => message.error = Some(s.clone()),
            (5, Value::U32(n)) => message.reply_serial = Some(*n),
            (6, Value::Str(s)) => message.destination = Some(s.clone()),
            (7, Value::Str(s)) => message.sender = Some(s.clone()),
            (8, Value::Signature(s)) => signature = s.clone(),
            _ => {}
        }
    }
    reader.pad(8)?;
    let mut rest = signature.as_str();
    while !rest.is_empty() {
        let (value, next) = reader.value(rest)?;
        message.body.push(value);
        rest = next;
    }
    Ok(message)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hello() -> Call<'static> {
        Call {
            destination: "org.freedesktop.DBus",
            path: "/org/freedesktop/DBus",
            interface: "org.freedesktop.DBus",
            member: "Hello",
            body: vec![],
        }
    }

    fn encode_call(call: &Call, serial: u32) -> Vec<u8> {
        encode(&Message { serial, ..Message::from(call) })
    }

    #[test]
    fn a_call_on_the_wire() {
        let bytes = encode_call(&hello(), 1);
        // Little-endian, a method call, no flags, version 1, no body, serial 1.
        assert_eq!(&bytes[..12], &[b'l', 1, 0, 1, 0, 0, 0, 0, 1, 0, 0, 0]);
        // The header fields: the path first, as (yv) with the variant's signature `o`.
        assert_eq!(&bytes[16..24], &[1, 1, b'o', 0, 21, 0, 0, 0]);
        assert_eq!(&bytes[24..46], b"/org/freedesktop/DBus\0");
        assert_eq!(bytes.len() % 8, 0);
        let fields_len = u32::from_le_bytes(bytes[12..16].try_into().unwrap()) as usize;
        assert_eq!(bytes.len(), (16 + fields_len).div_ceil(8) * 8);
    }

    #[test]
    fn messages_read_back() {
        let attributes =
            BTreeMap::from([("service".to_owned(), "kernoid".to_owned()), ("username".into(), "a@x".into())]);
        let body = vec![
            Value::Str("plain".into()),
            Value::Variant(Box::new(Value::Str(String::new()))),
            Value::string_dict(&attributes),
            Value::Struct(vec![
                Value::Path("/s/1".into()),
                Value::bytes(&[]),
                Value::bytes(b"key"),
                Value::Str("t".into()),
            ]),
            Value::Bool(true),
            Value::Array("o".into(), vec![]),
            Value::Array(
                "{sv}".into(),
                vec![Value::Entry(Box::new(Value::Str("a".into())), Box::new(Value::Variant(Box::new(Value::U32(7)))))],
            ),
        ];
        let call = Call { body: body.clone(), ..hello() };
        let bytes = encode_call(&call, 9);
        assert_eq!(message_length(&bytes[..16].try_into().unwrap()).unwrap(), bytes.len());
        let message = decode(&bytes).unwrap();
        assert_eq!((message.kind, message.serial), (Kind::Call, 9));
        assert_eq!(message.member.as_deref(), Some("Hello"));
        assert_eq!(message.path.as_deref(), Some("/org/freedesktop/DBus"));
        assert_eq!(message.destination.as_deref(), Some("org.freedesktop.DBus"));
        assert_eq!(message.body, body);
        assert_eq!(message.body[3].signature(), "(oayays)");
        assert_eq!(message.body[6].get("a").and_then(Value::as_u32), Some(7));
    }

    #[test]
    fn numbers_in_both_orders() {
        let body = vec![
            Value::Byte(1),
            Value::I16(-2),
            Value::Byte(1),
            Value::U16(65535),
            Value::I32(-3),
            Value::Byte(1),
            Value::I64(i64::MIN),
            Value::U64(u64::MAX),
            Value::F64(-0.5),
            Value::Array("(iu)".into(), vec![Value::Struct(vec![Value::I32(i32::MIN), Value::U32(u32::MAX)])]),
        ];
        let signal = Message { serial: 3, ..Message::signal("/a", "b.c", "D", body.clone()) };
        assert_eq!(decode(&encode(&signal)).unwrap(), signal);
        // Big-endian, by hand: `n`, `x` and `d` with their padding.
        let mut data = vec![0, 0, 0xff, 0xfe, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 0];
        data.extend_from_slice(&1.5f64.to_be_bytes());
        let mut reader = Reader { data: &data, at: 1, little: false, depth: 0 };
        assert_eq!(reader.value("n").unwrap().0, Value::I16(-2));
        assert_eq!(reader.value("x").unwrap().0, Value::I64(256));
        assert_eq!(reader.value("d").unwrap().0, Value::F64(1.5));
    }

    #[test]
    fn a_big_endian_reply() {
        // A method return in big-endian: reply serial 5, signature `s`, body "ok".
        let mut message = vec![b'B', 2, 0, 1, 0, 0, 0, 7, 0, 0, 0, 3];
        let fields: Vec<u8> = vec![
            5, 1, b'u', 0, 0, 0, 0, 5, // (yv): REPLY_SERIAL = 5
            8, 1, b'g', 0, 1, b's', 0, // (yv): SIGNATURE = "s"
        ];
        message.extend_from_slice(&(fields.len() as u32).to_be_bytes());
        message.extend_from_slice(&fields);
        while message.len() % 8 != 0 {
            message.push(0);
        }
        message.extend_from_slice(&[0, 0, 0, 2, b'o', b'k', 0]);
        assert_eq!(message_length(&message[..16].try_into().unwrap()).unwrap(), message.len());
        let message = decode(&message).unwrap();
        assert_eq!((message.kind, message.serial, message.reply_serial), (Kind::Return, 3, Some(5)));
        assert_eq!(message.body, vec![Value::Str("ok".into())]);
    }

    #[test]
    fn broken_messages_are_errors() {
        let bytes = encode_call(&Call { body: vec![Value::Str("x".into())], ..hello() }, 1);
        for cut in [0, 5, 13, 20, bytes.len() - 1] {
            assert!(decode(&bytes[..cut]).is_err(), "{cut}");
        }
        let mut huge = [0u8; 16];
        huge[0] = b'l';
        huge[4..8].copy_from_slice(&u32::MAX.to_le_bytes());
        assert!(message_length(&huge).is_err());
        huge[0] = b'x';
        assert!(message_length(&huge).is_err());
        // Variants nested beyond the limit.
        let mut deep = Value::U32(1);
        for _ in 0..100 {
            deep = Value::Variant(Box::new(deep));
        }
        assert!(decode(&encode_call(&Call { body: vec![deep], ..hello() }, 1)).is_err());
        assert!(complete_type("(ss").is_err() && complete_type("a").is_err());
        // An array of empty structures, which would never end, and a signature that is not ASCII.
        let endless = Value::Array("()".into(), vec![Value::Struct(vec![]), Value::U64(1)]);
        assert!(decode(&encode_call(&Call { body: vec![endless], ..hello() }, 1)).is_err());
        let mut reader = Reader { data: &[2, 0xc3, 0xa9, 0, 0], at: 0, little: true, depth: 0 };
        assert!(reader.value("v").is_err());
    }

    #[test]
    fn a_string_holds_no_zero() {
        let message = decode(&encode_call(&Call { body: vec!["a\0b".into()], ..hello() }, 1)).unwrap();
        assert_eq!(message.body, vec![Value::from("ab")]);
    }
}
