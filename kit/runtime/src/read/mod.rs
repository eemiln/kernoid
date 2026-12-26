// SPDX-License-Identifier: MIT
//! A program's settings: a TOML file, overridden by environment variables. Two underscores separate the levels of a key.
//! Values from the environment are parsed as TOML values where possible (`true`, `10`, `["api"]`) and taken as strings
//! otherwise; a setting that is text gets the text of the variable either way, so that a password may consist of digits.
//!
//! ```
//! use kernoid_runtime::Secret;
//!
//! #[derive(serde::Deserialize)]
//! struct Settings {
//!     listen: String,
//!     password: Secret,
//! }
//!
//! let env = [("NOTES__PASSWORD".to_owned(), "123456".to_owned())];
//! let settings: Settings = kernoid_runtime::read("listen = '[::]:8080'", env, "NOTES__")?;
//! assert_eq!((settings.listen.as_str(), settings.password.expose()), ("[::]:8080", "123456"));
//! # Ok::<(), kernoid_runtime::read::Error>(())
//! ```

mod env;

use std::path::Path;

/// Why settings cannot be read.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("cannot read {path}: {source}")]
    Read { path: String, source: std::io::Error },
    #[error("invalid configuration: {0}")]
    Invalid(#[from] toml::de::Error),
    #[error("environment variable {0} does not name a key")]
    EnvKey(String),
    #[error("environment variable {0} overrides a key that is not a table")]
    EnvConflict(String),
}

/// The text of a configuration file; empty without one.
pub fn text_of(path: Option<&Path>) -> Result<String, Error> {
    let Some(path) = path else { return Ok(String::new()) };
    std::fs::read_to_string(path).map_err(|source| Error::Read { path: path.display().to_string(), source })
}

/// Reads a program's settings from `toml`, overridden by the variables of `env` that begin with `prefix`:
/// `EXAMPLE__A__B=value` sets the key `a.b` for the prefix `EXAMPLE__`.
///
/// Tables whose settings only someone else knows go into a newtype named `Modules` (e.g. around a
/// `BTreeMap<String, toml::Table>`): there a variable that parses as a number stays one, as nothing says that it is text.
pub fn read<T: serde::de::DeserializeOwned>(
    toml: &str,
    env: impl IntoIterator<Item = (String, String)>,
    prefix: &str,
) -> Result<T, Error> {
    let mut table: toml::Table = toml.parse()?;
    let mut texts = env::Texts::new();
    for (name, value) in env {
        let Some(key) = name.strip_prefix(prefix) else { continue };
        let path: Vec<String> = key.split("__").map(str::to_lowercase).collect();
        if path.iter().any(String::is_empty) {
            return Err(Error::EnvKey(name));
        }
        let parsed = parse_env_value(&value);
        let text = (!parsed.is_str()).then_some(value);
        set(&mut table, &path, parsed).map_err(|()| Error::EnvConflict(name))?;
        texts.remove(&path);
        texts.extend(text.map(|text| (path, text)));
    }
    Ok(T::deserialize(env::Setting::root(table, &texts))?)
}

fn parse_env_value(value: &str) -> toml::Value {
    toml::from_str::<toml::Table>(&format!("v = {value}"))
        .ok()
        .and_then(|mut table| table.remove("v"))
        .unwrap_or_else(|| toml::Value::String(value.to_owned()))
}

fn set(table: &mut toml::Table, path: &[String], value: toml::Value) -> Result<(), ()> {
    let (last, parents) = path.split_last().ok_or(())?;
    let mut current = table;
    for key in parents {
        let entry = current.entry(key.clone()).or_insert_with(|| toml::Value::Table(toml::Table::new()));
        current = entry.as_table_mut().ok_or(())?;
    }
    current.insert(last.clone(), value);
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use serde::Deserialize;

    use super::*;
    use crate::{ForwardedHeaders, LogFormat, Secret, Tls};

    #[derive(Debug, Deserialize)]
    struct Modules(BTreeMap<String, toml::Table>);

    #[derive(Debug, Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Settings {
        password: Secret,
        port: u16,
        tls: Option<Tls>,
        #[serde(default)]
        format: LogFormat,
        #[serde(default)]
        headers: ForwardedHeaders,
        modules: Modules,
    }

    const FILE: &str = "password = \"file\"\nport = 80\n[modules.scan]\nsize = 1\n";

    fn settings(env: &[(&str, &str)]) -> Result<Settings, Error> {
        read(FILE, env.iter().map(|(name, value)| ((*name).to_owned(), (*value).to_owned())), "TEST__")
    }

    #[test]
    fn variables_override_the_file_and_text_stays_text() {
        let read = settings(&[]).unwrap();
        assert_eq!((read.password.expose(), read.port, read.format), ("file", 80, LogFormat::Text));
        assert_eq!(read.headers, ForwardedHeaders::DEFAULT);
        assert!(read.tls.is_none());
        let read = settings(&[
            ("TEST__PASSWORD", "0123"),
            ("TEST__PORT", "8080"),
            ("TEST__FORMAT", "json"),
            ("TEST__HEADERS", "forwarded"),
            ("TEST__TLS__CERTIFICATE", "/c.pem"),
            ("TEST__TLS__KEY", "/k.pem"),
            ("TEST__MODULES__SCAN__SIZE", "1000"),
            ("OTHER__PORT", "1"),
        ])
        .unwrap();
        assert_eq!((read.password.expose(), read.port, read.format), ("0123", 8080, LogFormat::Json));
        assert_eq!(read.headers, ForwardedHeaders::Forwarded);
        assert_eq!(read.tls.unwrap().key, Path::new("/k.pem"));
        assert_eq!(read.modules.0["scan"]["size"].as_integer(), Some(1000));
    }

    #[test]
    fn what_names_no_setting_is_refused() {
        assert!(matches!(settings(&[("TEST__TLS____KEY", "x")]), Err(Error::EnvKey(_))));
        assert!(matches!(settings(&[("TEST__PORT__X", "x")]), Err(Error::EnvConflict(_))));
        assert!(matches!(settings(&[("TEST__PROT", "1")]), Err(Error::Invalid(_))));
        assert!(matches!(text_of(Some(Path::new("/nowhere/at/all.toml"))), Err(Error::Read { .. })));
        assert_eq!(text_of(None).unwrap(), "");
    }

    #[test]
    fn a_secret_is_not_printed() {
        assert!(!format!("{:?}", settings(&[]).unwrap()).contains("file"));
    }
}
