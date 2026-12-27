// SPDX-License-Identifier: MIT
//! Asking for a password on the terminal without showing what is typed (feature `terminal`, on Unix): [`read_hidden`].
//!
//! The echo is back on afterwards whatever happens to the question: an error, a panic, or Ctrl+C – which ends the
//! program, but only once the terminal is as it was.
//!
//! Except for a signal another program sends (SIGTERM, SIGHUP) that ends the program while it asks: the echo stays off, as
//! nothing of the program runs any more. Only a signal handler could turn it on, and to install one in safe Rust replaces
//! what the signal does for as long as the program runs – that is the program's to decide. One with handlers of its own
//! turns the echo on in them: with the terminal's settings, read before it asks.

use std::fs::File;
use std::io::{Error, ErrorKind, Read, Result, Write};

use rustix::process::{Signal, getpid, kill_process};
use rustix::termios::{LocalModes, OptionalActions, SpecialCodeIndex, Termios, tcgetattr, tcsetattr};
use zeroize::Zeroizing;

/// What a special character is set to so that no key is it (`_POSIX_VDISABLE`).
const NO_KEY: u8 = if cfg!(any(target_os = "linux", target_os = "android")) { 0 } else { 0xff };

/// What came of asking.
#[derive(Debug, PartialEq)]
enum Typed {
    Line(Zeroizing<String>),
    /// Ctrl+C or Ctrl+\, whose signal is still to be sent.
    Stopped(Signal),
}

/// Shows `prompt`, reads a line and does not show what is typed. It asks the terminal itself (`/dev/tty`), also when the
/// standard streams lead elsewhere; without a terminal it fails, and says so. What was typed is overwritten in memory: here
/// before it returns, the password itself when the caller drops it.
pub fn read_hidden(prompt: &str) -> Result<Zeroizing<String>> {
    match ask(&terminal("/dev/tty")?, prompt)? {
        Typed::Line(line) => Ok(line),
        Typed::Stopped(signal) => {
            // Now that the echo is on again, what the key does otherwise: it ends the program.
            kill_process(getpid(), signal)?;
            Err(Error::new(ErrorKind::Interrupted, "interrupted"))
        }
    }
}

/// The terminal at `path`, to read and to write.
fn terminal(path: &str) -> Result<File> {
    let open = File::options().read(true).write(true).open(path);
    open.map_err(|error| Error::new(error.kind(), format!("no terminal to ask on ({path}: {error})")))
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
fn ask(mut tty: &File, prompt: &str) -> Result<Typed> {
    let hidden = Hidden::new(tty)?;
    tty.write_all(prompt.as_bytes())?;
    tty.flush()?;
    let (mut line, mut piece) = (Zeroizing::new(Vec::new()), Zeroizing::new([0; 1024]));
    // The terminal hands out one line at a time.
    loop {
        let read = match tty.read(&mut *piece) {
            Err(error) if error.kind() == ErrorKind::Interrupted => continue,
            read => read?,
        };
        append(&mut line, &piece[..read]);
        let Some(&last) = piece[..read].last() else {
            // Ctrl+D shows no newline.
            tty.write_all(b"\n")?;
            break;
        };
        if let Some(signal) = hidden.signal(last) {
            tty.write_all(b"\n")?;
            return Ok(Typed::Stopped(signal));
        }
        if last == b'\n' {
            break;
        }
    }
    let line = std::str::from_utf8(&line).map_err(|error| Error::new(ErrorKind::InvalidData, error))?;
    Ok(Typed::Line(Zeroizing::new(without_newline(line).to_owned())))
}

/// Adds `piece` to `line`. Where that needs a larger buffer, the smaller one is overwritten; a `Vec` that grows by itself
/// leaves its content behind.
fn append(line: &mut Zeroizing<Vec<u8>>, piece: &[u8]) {
    let len = line.len() + piece.len();
    if len > line.capacity() {
        let mut larger = Zeroizing::new(Vec::with_capacity(len.next_power_of_two().max(4096)));
        larger.extend_from_slice(line);
        *line = larger;
    }
    line.extend_from_slice(piece);
}

/// A line read, without its line end.
fn without_newline(line: &str) -> &str {
    line.trim_end_matches(['\n', '\r'])
}

#[cfg(test)]
mod tests {
    use std::fs::File;
    use std::io::{ErrorKind, Read, Write};

    use rustix::process::Signal;
    use rustix::pty::{OpenptFlags, grantpt, openpt, ptsname, unlockpt};
    use rustix::termios::{LocalModes, SpecialCodeIndex, tcgetattr};

    use super::{Typed, append, ask, terminal, without_newline};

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
        assert_eq!(read.unwrap(), Typed::Line("gehim".to_owned().into()));
        assert_eq!(String::from_utf8(shown).unwrap(), "Password: \r\nafter");
    }

    #[test]
    fn a_long_line_is_read_whole() {
        // Below what a terminal takes in one line (macOS 1024).
        let long = "x".repeat(1000);
        assert_eq!(typed(format!("{long}\n").as_bytes()).0.unwrap(), Typed::Line(long.into()));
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
        let (read, shown) = typed(&[4]);
        assert_eq!(read.unwrap(), Typed::Line(String::new().into()));
        assert_eq!(String::from_utf8(shown).unwrap(), "Password: \r\nafter");
    }

    #[test]
    fn line_ends() {
        assert_eq!(without_newline("secret\r\n"), "secret");
        assert_eq!(without_newline("se cret\n"), "se cret");
    }

    #[test]
    fn a_line_in_pieces_is_whole() {
        let mut line = Vec::new().into();
        let pieces: Vec<Vec<u8>> = (0..9).map(|n| vec![b'a' + n; 1024]).collect();
        for piece in &pieces {
            append(&mut line, piece);
        }
        assert_eq!(*line, pieces.concat());
    }

    #[test]
    fn no_terminal() {
        let error = terminal("/dev/no such terminal").unwrap_err();
        assert_eq!(error.kind(), ErrorKind::NotFound);
        assert!(error.to_string().starts_with("no terminal to ask on (/dev/no such terminal: "), "{error}");
    }
}
