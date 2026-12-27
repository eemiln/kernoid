// SPDX-License-Identifier: MIT
//! A small, blocking D-Bus client, kernoid's own, written from the D-Bus Specification: values and messages
//! ([`Value`], [`Message`], [`encode`], [`decode`]), the session bus with calls and signals ([`Bus`]), and objects of
//! one's own that others call ([`Object`]). On the standard library, without unsafe code.
//!
//! The key store of kernoid-crypt speaks to the Secret Service through it, kernoid-desktop to the desktop's
//! notifications and its panel. Not here: the system bus, file descriptors (type `h`).

#[cfg(doctest)]
#[doc = include_str!("../README.md")]
struct Readme;

mod wire;
pub use wire::{Call, Kind, Message, Value, decode, encode, message_length};

#[cfg(unix)]
mod bus;
#[cfg(unix)]
mod object;
#[cfg(unix)]
pub use bus::{Bus, Sender};
#[cfg(unix)]
pub use object::{Object, Refusal};

/// What goes wrong on the bus.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum Error {
    /// There is no session bus, or none this can reach.
    #[error("{0}")]
    Unreachable(String),
    /// The connection broke.
    #[error("the session bus: {0}")]
    Io(#[from] std::io::Error),
    /// Nothing came in the time given.
    #[error("the session bus: no answer in time")]
    Time,
    /// The bus did not accept the user.
    #[error("the session bus refused the login: {0}")]
    Login(String),
    /// The answer to a call is an error, with its name (`org.freedesktop.DBus.Error.ServiceUnknown`).
    #[error("{name}: {detail}")]
    Refused { name: String, detail: String },
    /// Another program has the name asked for.
    #[error("the name {0} is taken on the session bus")]
    NameTaken(String),
    /// What came is not a message as the specification has it.
    #[error("{0}")]
    Malformed(String),
}
