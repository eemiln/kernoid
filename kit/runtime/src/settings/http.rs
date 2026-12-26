// SPDX-License-Identifier: MIT
//! Settings of a program that serves HTTP (`serve`).

use std::path::PathBuf;

use serde::Deserialize;

/// A certificate for serving HTTPS, from files (`serve::certificates`).
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Tls {
    /// PEM file with the certificate chain, leaf first.
    pub certificate: PathBuf,
    /// PEM file with the private key.
    pub key: PathBuf,
}

/// The headers in which a reverse proxy names the client, the host it asked for and the scheme.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ForwardedHeaders {
    /// `X-Forwarded-For`, `X-Forwarded-Host` and `X-Forwarded-Proto`, as Caddy, nginx, Traefik and HAProxy set them.
    XForwarded,
    /// `Forwarded` (RFC 7239).
    Forwarded,
}

impl ForwardedHeaders {
    /// What is read unless the configuration says otherwise.
    pub const DEFAULT: Self = Self::XForwarded;
}

impl Default for ForwardedHeaders {
    fn default() -> Self {
        Self::DEFAULT
    }
}
