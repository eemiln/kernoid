// SPDX-License-Identifier: AGPL-3.0-or-later
//! What the commands print. Much of it others wrote – what a device calls itself, the name of a calendar, another
//! server's answer –, and a terminal obeys control characters: they could write over other lines. So `println!` and
//! `eprintln!` mean these in all commands: one line, whatever is in it, what is hidden written as numbers.

use std::borrow::Cow;

use kernoid_accounts::text::{escaped, is_hidden};

macro_rules! println {
    () => { std::println!() };
    ($($arg:tt)*) => { std::println!("{}", $crate::cli::out::line(&std::format!($($arg)*))) };
}

macro_rules! eprintln {
    ($($arg:tt)*) => { std::eprintln!("{}", $crate::cli::out::line(&std::format!($($arg)*))) };
}

/// One line. The tabs between columns stay.
pub(crate) fn line(text: &str) -> String {
    text.split('\t').map(escaped).collect::<Vec<_>>().join("\t")
}

/// Several, as an error with its causes.
pub(crate) fn lines(text: &str) -> String {
    text.split('\n').map(line).collect::<Vec<_>>().join("\n")
}

/// Data others wrote, in whole: as it is for a file or another program, but on a terminal with what is hidden written as
/// numbers. The ends of its lines stay.
pub(crate) fn data(text: &str, terminal: bool) -> Cow<'_, str> {
    if terminal { lines(&text.replace("\r\n", "\n")).into() } else { text.into() }
}

/// JSON, which says the same with its own escapes.
pub(crate) fn json(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        if c != '\n' && is_hidden(c) {
            c.encode_utf16(&mut [0; 2]).iter().for_each(|unit| out.push_str(&format!("\\u{unit:04x}")));
        } else {
            out.push(c);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_terminal_obeys_nobody() {
        assert_eq!(line("id\tDAVx5\u{1b}[2K\u{1b}[1A\r\nroot"), "id\tDAVx5\\u{1b}[2K\\u{1b}[1A\\u{d}\\u{a}root");
        assert_eq!(lines("Error: x\n\u{202e}y"), "Error: x\n\\u{202e}y");
        let card = "BEGIN:VCARD\r\nFN:Eve\u{1b}[2J\r\nEND:VCARD\r\n";
        assert_eq!(data(card, true), "BEGIN:VCARD\nFN:Eve\\u{1b}[2J\nEND:VCARD\n");
        assert_eq!(data(card, false), card, "a file or a pipe gets it unchanged");
        assert_eq!(json("{\n\"a\": \"\u{202e}\u{e0001}\"}"), "{\n\"a\": \"\\u202e\\udb40\\udc01\"}");
        let text: String = serde_json::from_str(&json("\"\u{202e}\u{e0001}\"")).unwrap();
        assert_eq!(text, "\u{202e}\u{e0001}");
    }
}
