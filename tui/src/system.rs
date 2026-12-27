// SPDX-License-Identifier: AGPL-3.0-or-later
//! What the terminal app asks of the system, in kernoid's own code: reading a password without showing it
//! (`read_hidden`: termios on Unix, the console's mode on Windows) and the user's download directory (`download_dir`).
//! The system's key store is the SDK's (`kernoid_client::keystore`), shared with kernoid's apps.
//!
//! The only unsafe code of the app is here, and only on Windows: calls of the console's C interface (windows-sys), each
//! with what it relies on.

use std::path::PathBuf;

/// Asks for a password on the terminal and reads it without showing it.
pub fn read_hidden(prompt: &str) -> Result<String, String> {
    terminal::read_hidden(prompt).map_err(|error| format!("reading the password: {error}"))
}

#[cfg(unix)]
mod terminal {
    use std::fs::File;
    use std::io::{Error, ErrorKind, Read, Result, Write};

    use rustix::process::{Signal, getpid, kill_process};
    use rustix::termios::{LocalModes, OptionalActions, SpecialCodeIndex, Termios, tcgetattr, tcsetattr};

    /// What a special character is set to so that no key is it (`_POSIX_VDISABLE`).
    const NO_KEY: u8 = if cfg!(any(target_os = "linux", target_os = "android")) { 0 } else { 0xff };

    /// What came of asking.
    #[derive(Debug, PartialEq)]
    pub enum Typed {
        Line(String),
        /// Ctrl+C or Ctrl+\, whose signal is still to be sent.
        Stopped(Signal),
    }

    pub fn read_hidden(prompt: &str) -> Result<String> {
        // The terminal itself, also when the standard streams are redirected.
        let tty = File::options().read(true).write(true).open("/dev/tty")?;
        match ask(&tty, prompt)? {
            Typed::Line(line) => Ok(line),
            Typed::Stopped(signal) => {
                // Now that the echo is on again, what the key does otherwise: it ends the program.
                kill_process(getpid(), signal)?;
                Err(Error::new(ErrorKind::Interrupted, "interrupted"))
            }
        }
    }

    /// The terminal with its echo off; as it was before when dropped, also when reading fails or panics.
    struct Hidden<'a> {
        tty: &'a File,
        before: Termios,
    }

    impl<'a> Hidden<'a> {
        /// Ctrl+C and Ctrl+\ end the line instead of the program, which could not turn the echo on again.
        fn new(tty: &'a File) -> Result<Self> {
            let before = tcgetattr(tty)?;
            let mut hidden = before.clone();
            hidden.local_modes.remove(LocalModes::ECHO);
            // The newline the user types is still shown.
            hidden.local_modes.insert(LocalModes::ECHONL);
            for (key, end) in
                [(SpecialCodeIndex::VINTR, SpecialCodeIndex::VEOL), (SpecialCodeIndex::VQUIT, SpecialCodeIndex::VEOL2)]
            {
                hidden.special_codes[end] = before.special_codes[key];
                hidden.special_codes[key] = NO_KEY;
            }
            let guard = Self { tty, before };
            tcsetattr(tty, OptionalActions::Now, &hidden)?;
            Ok(guard)
        }

        /// The signal of a key that ends the line.
        fn signal(&self, key: u8) -> Option<Signal> {
            let is = |index| key != NO_KEY && key == self.before.special_codes[index];
            if is(SpecialCodeIndex::VINTR) {
                Some(Signal::INT)
            } else {
                is(SpecialCodeIndex::VQUIT).then_some(Signal::QUIT)
            }
        }
    }

    impl Drop for Hidden<'_> {
        fn drop(&mut self) {
            let _ = tcsetattr(self.tty, OptionalActions::Now, &self.before);
        }
    }

    /// Reads a line of `tty` without showing it.
    pub fn ask(mut tty: &File, prompt: &str) -> Result<Typed> {
        let hidden = Hidden::new(tty)?;
        tty.write_all(prompt.as_bytes())?;
        tty.flush()?;
        let (mut line, mut piece) = (Vec::new(), [0; 1024]);
        // The terminal hands out one line at a time.
        loop {
            let read = match tty.read(&mut piece) {
                Err(error) if error.kind() == ErrorKind::Interrupted => continue,
                read => read?,
            };
            line.extend_from_slice(&piece[..read]);
            let Some(&last) = piece[..read].last() else { break };
            if let Some(signal) = hidden.signal(last) {
                tty.write_all(b"\n")?;
                return Ok(Typed::Stopped(signal));
            }
            if last == b'\n' {
                break;
            }
        }
        let line = String::from_utf8(line).map_err(|error| Error::new(ErrorKind::InvalidData, error.utf8_error()))?;
        Ok(Typed::Line(super::without_newline(line)))
    }
}

#[cfg(windows)]
#[allow(unsafe_code, reason = "the console's mode is a C interface; each call says what it relies on")]
mod terminal {
    use std::io::Write;
    use windows_sys::Win32::System::Console::{
        ENABLE_ECHO_INPUT, GetConsoleMode, GetStdHandle, STD_INPUT_HANDLE, SetConsoleMode,
    };

    pub fn read_hidden(prompt: &str) -> std::io::Result<String> {
        // SAFETY: asks for the process's input handle, nothing else.
        let input = unsafe { GetStdHandle(STD_INPUT_HANDLE) };
        let mut mode = 0;
        // SAFETY: `input` is the process's input handle; `mode` is written by the call.
        if unsafe { GetConsoleMode(input, &mut mode) } == 0 {
            return Err(std::io::Error::last_os_error());
        }
        eprint!("{prompt}");
        std::io::stderr().flush()?;
        // SAFETY: as above; the mode is put back below on every path.
        if unsafe { SetConsoleMode(input, mode & !ENABLE_ECHO_INPUT) } == 0 {
            return Err(std::io::Error::last_os_error());
        }
        let mut line = String::new();
        let read = std::io::stdin().read_line(&mut line);
        // SAFETY: as above, with the mode read at the start.
        unsafe { SetConsoleMode(input, mode) };
        eprintln!();
        read?;
        Ok(super::without_newline(line))
    }
}

/// A line read, without its line end.
fn without_newline(mut line: String) -> String {
    while line.ends_with(['\n', '\r']) {
        line.pop();
    }
    line
}

/// The user's download directory, if the system names one.
pub fn download_dir() -> Option<PathBuf> {
    let home = std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).map(PathBuf::from)?;
    if cfg!(any(target_os = "macos", windows)) {
        // The place both systems make it in (a Downloads folder moved elsewhere on Windows is not followed).
        return Some(home.join("Downloads"));
    }
    // The XDG user directories: `XDG_DOWNLOAD_DIR` in `$XDG_CONFIG_HOME/user-dirs.dirs`.
    let config = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .unwrap_or_else(|| home.join(".config"));
    let text = std::fs::read_to_string(config.join("user-dirs.dirs")).ok()?;
    user_dir(&text, "XDG_DOWNLOAD_DIR", &home)
}

/// A directory of `user-dirs.dirs`: `NAME="$HOME/…"` or `NAME="/…"`; `$HOME` alone is no download directory.
fn user_dir(text: &str, name: &str, home: &std::path::Path) -> Option<PathBuf> {
    text.lines().filter(|line| !line.trim_start().starts_with('#')).find_map(|line| {
        let value = line.trim().strip_prefix(name)?.trim_start().strip_prefix('=')?.trim();
        let value = value.strip_prefix('"')?.strip_suffix('"')?;
        if let Some(below) = value.strip_prefix("$HOME/") {
            (!below.is_empty()).then(|| home.join(below))
        } else if value.starts_with('/') {
            Some(PathBuf::from(value))
        } else {
            None
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn user_directories() {
        let home = std::path::Path::new("/home/a");
        let text = "# written by xdg-user-dirs-update\nXDG_DESKTOP_DIR=\"$HOME/Desktop\"\nXDG_DOWNLOAD_DIR=\"$HOME/Herunterladen\"\n";
        assert_eq!(user_dir(text, "XDG_DOWNLOAD_DIR", home), Some(PathBuf::from("/home/a/Herunterladen")));
        assert_eq!(
            user_dir("XDG_DOWNLOAD_DIR=\"/data/dl\"", "XDG_DOWNLOAD_DIR", home),
            Some(PathBuf::from("/data/dl"))
        );
        assert_eq!(user_dir("XDG_DOWNLOAD_DIR=\"$HOME/\"", "XDG_DOWNLOAD_DIR", home), None);
        assert_eq!(user_dir("#XDG_DOWNLOAD_DIR=\"/x\"", "XDG_DOWNLOAD_DIR", home), None);
        assert_eq!(user_dir("XDG_DOWNLOAD_DIRX=\"/x\"", "XDG_DOWNLOAD_DIR", home), None);
    }

    #[test]
    fn line_ends() {
        assert_eq!(without_newline("secret\r\n".into()), "secret");
        assert_eq!(without_newline("se cret\n".into()), "se cret");
    }

    /// A terminal of the test's own: what it shows and is typed into, and the program's side.
    #[cfg(unix)]
    mod terminal {
        use std::fs::File;
        use std::io::{ErrorKind, Read, Write};

        use rustix::process::Signal;
        use rustix::pty::{OpenptFlags, grantpt, openpt, ptsname, unlockpt};
        use rustix::termios::{LocalModes, SpecialCodeIndex, tcgetattr};

        use super::super::terminal::{Typed, ask};

        /// What `ask` makes of `keys` typed at its prompt, and what the terminal showed.
        fn typed(keys: &[u8]) -> (std::io::Result<Typed>, Vec<u8>) {
            let screen = openpt(OpenptFlags::RDWR | OpenptFlags::NOCTTY).unwrap();
            grantpt(&screen).unwrap();
            unlockpt(&screen).unwrap();
            let name = ptsname(&screen, Vec::new()).unwrap().into_string().unwrap();
            let tty = File::options().read(true).write(true).open(name).unwrap();
            let mut screen = File::from(screen);

            let state = || {
                let now = tcgetattr(&tty).unwrap();
                let codes =
                    [SpecialCodeIndex::VINTR, SpecialCodeIndex::VQUIT, SpecialCodeIndex::VEOL, SpecialCodeIndex::VEOL2];
                (now.local_modes, codes.map(|code| now.special_codes[code]))
            };
            let before = state();
            assert!(before.0.contains(LocalModes::ECHO));
            let (read, shown) = std::thread::scope(|scope| {
                let asked = scope.spawn(|| ask(&tty, "Password: "));
                let mut shown = Vec::new();
                while !shown.ends_with(b"Password: ") {
                    let mut byte = [0];
                    screen.read_exact(&mut byte).unwrap();
                    shown.push(byte[0]);
                }
                assert!(!state().0.contains(LocalModes::ECHO));
                screen.write_all(keys).unwrap();
                (asked.join().unwrap(), shown)
            });
            assert_eq!(state(), before, "as it was");
            // Shown again: what is typed from here on.
            screen.write_all(b"after").unwrap();
            let mut shown = shown;
            while !shown.ends_with(b"after") {
                let mut byte = [0];
                screen.read_exact(&mut byte).unwrap();
                shown.push(byte[0]);
            }
            (read, shown)
        }

        #[test]
        fn a_line_is_read_and_not_shown() {
            let (read, shown) = typed("gehe\u{7f}im\n".as_bytes());
            assert_eq!(read.unwrap(), Typed::Line("gehim".into()));
            assert_eq!(String::from_utf8(shown).unwrap(), "Password: \r\nafter");
        }

        #[test]
        fn a_long_line_is_read_whole() {
            // Below what a terminal takes in one line (macOS 1024).
            let long = "x".repeat(1000);
            assert_eq!(typed(format!("{long}\n").as_bytes()).0.unwrap(), Typed::Line(long));
        }

        #[test]
        fn the_echo_is_back_after_ctrl_c() {
            for (key, signal) in [(3, Signal::INT), (0x1c, Signal::QUIT)] {
                let (read, shown) = typed(&[b'a', b'b', key]);
                assert_eq!(read.unwrap(), Typed::Stopped(signal));
                assert_eq!(String::from_utf8(shown).unwrap(), "Password: \r\nafter");
            }
        }

        #[test]
        fn the_echo_is_back_after_an_error() {
            assert_eq!(typed(b"\xff\n").0.unwrap_err().kind(), ErrorKind::InvalidData);
        }

        #[test]
        fn ctrl_d_is_an_empty_line() {
            assert_eq!(typed(&[4]).0.unwrap(), Typed::Line(String::new()));
        }
    }
}
