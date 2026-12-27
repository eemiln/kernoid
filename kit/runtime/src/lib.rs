// SPDX-License-Identifier: MIT
//! What every program needs to run, each part a feature and none on by default: its command line, its settings, its
//! errors, its logs, and serving HTTP. kernoid's own programs are built with it, and so may others be. Not an async
//! runtime: `serve` runs on tokio.
//!
//! | Feature | Holds |
//! |---|---|
//! | `cli` | `cli` and `commands!`: arguments and environment variables read into the program's types, with help and exit codes |
//! | `error` | `error`, `bail!`, `ensure!`, `format_err!`: any error, with context added on its way up |
//! | `read` | `read`, `text_of`: settings from a TOML file and environment variables; brings `secret` |
//! | `secret` | `Secret`: a setting that `Debug` does not print |
//! | `logging` | `logging`: a `tracing` subscriber that writes text or JSON, with a filter of targets and levels |
//! | `net` | [`IpNet`]: a network of IPv4 or IPv6 addresses, read from settings and asked for an address |
//! | `system` | [`system`]: the user's folders for data, settings and caches, the computer's name |
//! | `terminal` | `terminal`: asks for a password without showing it, on Unix |
//! | `block-on` | [`block_on`]: waits for a future without an async runtime |
//! | `serve` | `serve`: HTTP, plain or over TLS, clients behind proxies, what one address may ask, certificates from files |
//!
//! The settings of `serve` ([`Tls`], [`ForwardedHeaders`]) and of `logging` ([`LogFormat`]) are there with `read`, too,
//! so that a crate can hold them without serving or logging itself.

#[cfg(feature = "block-on")]
mod block_on;
#[cfg(feature = "cli")]
pub mod cli;
#[cfg(feature = "error")]
pub mod error;
#[cfg(feature = "logging")]
pub mod logging;
#[cfg(feature = "net")]
mod net;
#[cfg(feature = "read")]
pub mod read;
#[cfg(feature = "secret")]
mod secret;
#[cfg(feature = "serve")]
pub mod serve;
mod settings;
#[cfg(feature = "system")]
pub mod system;
#[cfg(all(feature = "terminal", unix))]
pub mod terminal;

#[cfg(feature = "block-on")]
pub use block_on::block_on;
#[cfg(feature = "net")]
pub use net::{IpNet, IpNetError};
#[cfg(feature = "read")]
pub use read::{read, text_of};
#[cfg(feature = "secret")]
pub use secret::Secret;
#[cfg(any(feature = "read", feature = "serve"))]
pub use settings::http::{ForwardedHeaders, Tls};
#[cfg(any(feature = "read", feature = "logging"))]
pub use settings::log::LogFormat;
