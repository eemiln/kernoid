// SPDX-License-Identifier: MIT
//! Settings that belong to a part of this crate, but are there without it.

#[cfg(any(feature = "read", feature = "serve"))]
pub mod http;
#[cfg(any(feature = "read", feature = "logging"))]
pub mod log;
