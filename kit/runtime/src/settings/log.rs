// SPDX-License-Identifier: MIT
//! Settings of a program's logs (`logging`).

use serde::Deserialize;

/// How log lines are written (`logging`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum LogFormat {
    #[default]
    Text,
    Json,
}
