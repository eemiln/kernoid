// SPDX-License-Identifier: MIT
//! What the system says about where a program runs (feature `system`): the folders of its user, and the computer's name.
//!
//! | | macOS | Linux and others | Windows |
//! |---|---|---|---|
//! | [`home_dir`] | `$HOME` | `$HOME` | `%USERPROFILE%` |
//! | [`data_dir`] | `~/Library/Application Support` | `$XDG_DATA_HOME`, `~/.local/share` | `%APPDATA%` |
//! | [`config_dir`] | `~/Library/Application Support` | `$XDG_CONFIG_HOME`, `~/.config` | `%APPDATA%` |
//! | [`cache_dir`] | `~/Library/Caches` | `$XDG_CACHE_HOME`, `~/.cache` | `%LOCALAPPDATA%` |
//!
//! A program keeps its files in a folder of its name below them. They are the folders the crate `dirs` gives, so that a
//! program that used it finds what it kept. A relative path in an `XDG_` variable counts as not set, as the XDG Base
//! Directory Specification has it. Nothing here says that a folder is there.

use std::{ffi::OsString, path::PathBuf};

/// The user's own folder: what the environment says, or else the system's list of users.
pub fn home_dir() -> Option<PathBuf> {
    std::env::home_dir().filter(|home| !home.as_os_str().is_empty())
}

/// Where the user's data lies.
pub fn data_dir() -> Option<PathBuf> {
    System::here().find(Folder::Data)
}

/// Where the user's settings lie.
pub fn config_dir() -> Option<PathBuf> {
    System::here().find(Folder::Config)
}

/// Where a program keeps what it can make again; the system or the user may remove it.
pub fn cache_dir() -> Option<PathBuf> {
    System::here().find(Folder::Cache)
}

#[derive(Debug, Clone, Copy)]
enum Folder {
    Data,
    Config,
    Cache,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Apple,
    Windows,
    Other,
}

/// What a folder depends on.
struct System<E> {
    kind: Kind,
    environment: E,
    home: Option<PathBuf>,
}

impl System<fn(&str) -> Option<OsString>> {
    fn here() -> Self {
        let kind = match () {
            () if cfg!(target_vendor = "apple") => Kind::Apple,
            () if cfg!(windows) => Kind::Windows,
            () => Kind::Other,
        };
        System { kind, environment: |name| std::env::var_os(name), home: home_dir() }
    }
}

impl<E: Fn(&str) -> Option<OsString>> System<E> {
    fn find(&self, folder: Folder) -> Option<PathBuf> {
        let (variable, below) = match (self.kind, folder) {
            (Kind::Apple, Folder::Data | Folder::Config) => (None, "Library/Application Support"),
            (Kind::Apple, Folder::Cache) => (None, "Library/Caches"),
            (Kind::Windows, Folder::Data | Folder::Config) => (Some("APPDATA"), "AppData/Roaming"),
            (Kind::Windows, Folder::Cache) => (Some("LOCALAPPDATA"), "AppData/Local"),
            (Kind::Other, Folder::Data) => (Some("XDG_DATA_HOME"), ".local/share"),
            (Kind::Other, Folder::Config) => (Some("XDG_CONFIG_HOME"), ".config"),
            (Kind::Other, Folder::Cache) => (Some("XDG_CACHE_HOME"), ".cache"),
        };
        let named = variable.and_then(|name| (self.environment)(name)).map(PathBuf::from);
        named
            .filter(|path| path.is_absolute())
            // Piece by piece, for the separators of Windows.
            .or_else(|| Some(below.split('/').fold(self.home.clone()?, |path, name| path.join(name))))
    }
}

/// The computer's name, as its owner or its network set it – to show, or as the first name for a device; anything may
/// have it. `None` if the system says none. On Windows it is the short name in capitals (`%COMPUTERNAME%`).
pub fn host_name() -> Option<String> {
    #[cfg(unix)]
    let name = rustix::system::uname().nodename().to_string_lossy().into_owned();
    #[cfg(not(unix))]
    let name = std::env::var_os("COMPUTERNAME").unwrap_or_default().to_string_lossy().into_owned();
    Some(name).filter(|name| !name.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all(kind: Kind, environment: &[(&str, &str)], home: Option<&str>) -> [Option<PathBuf>; 3] {
        let environment =
            |name: &str| environment.iter().find(|(known, _)| *known == name).map(|(_, value)| OsString::from(value));
        let system = System { kind, environment, home: home.map(PathBuf::from) };
        [Folder::Data, Folder::Config, Folder::Cache].map(|folder| system.find(folder))
    }

    fn paths(paths: [&str; 3]) -> [Option<PathBuf>; 3] {
        paths.map(|path| Some(PathBuf::from(path)))
    }

    // Absolute paths and separators are the system's the tests run on.
    #[cfg(unix)]
    #[test]
    fn folders_of_each_system() {
        let home = Some("/home/ada");
        assert_eq!(
            all(Kind::Other, &[], home),
            paths(["/home/ada/.local/share", "/home/ada/.config", "/home/ada/.cache"])
        );
        let set = [("XDG_DATA_HOME", "/data"), ("XDG_CONFIG_HOME", "/config"), ("XDG_CACHE_HOME", "/cache")];
        assert_eq!(all(Kind::Other, &set, home), paths(["/data", "/config", "/cache"]));
        assert_eq!(all(Kind::Other, &set, None), paths(["/data", "/config", "/cache"]), "without a home");
        // Empty and relative ones do not count.
        let wrong = [("XDG_DATA_HOME", ""), ("XDG_CONFIG_HOME", "config"), ("XDG_CACHE_HOME", "./cache")];
        assert_eq!(all(Kind::Other, &wrong, home), all(Kind::Other, &[], home));

        let support = "/Users/ada/Library/Application Support";
        let mac = paths([support, support, "/Users/ada/Library/Caches"]);
        assert_eq!(all(Kind::Apple, &set, Some("/Users/ada")), mac, "macOS knows no XDG");

        let set = [("APPDATA", "/ada/roaming"), ("LOCALAPPDATA", "/ada/local")];
        assert_eq!(all(Kind::Windows, &set, home), paths(["/ada/roaming", "/ada/roaming", "/ada/local"]));
        let (roaming, local) = ("/home/ada/AppData/Roaming", "/home/ada/AppData/Local");
        assert_eq!(all(Kind::Windows, &[], home), paths([roaming, roaming, local]));

        for kind in [Kind::Other, Kind::Apple, Kind::Windows] {
            assert_eq!(all(kind, &[], None), [None, None, None]);
        }
    }

    #[cfg(unix)]
    #[test]
    fn the_name_is_the_one_uname_says() {
        let output = std::process::Command::new("uname").arg("-n").output().unwrap();
        assert_eq!(host_name().unwrap_or_default(), String::from_utf8_lossy(&output.stdout).trim_end());
    }
}
