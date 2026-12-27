// SPDX-License-Identifier: MIT
//! Windows: the notification area of the shell, spoken to from a hidden window on a thread of its own.

mod notification;
mod status_icon;
mod window;

pub use notification::notify;
pub use status_icon::StatusIcon;

/// `text` as UTF-16 in a field of fixed size, cut at a character and ended by a zero.
fn fill<const N: usize>(field: &mut [u16; N], text: &str) {
    let mut at = 0;
    for character in text.chars().filter(|c| *c != '\0') {
        if at + character.len_utf16() >= N {
            break;
        }
        at += character.encode_utf16(&mut field[at..]).len();
    }
    field[at..].fill(0);
}

/// `text` as UTF-16, ended by a zero.
fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().filter(|unit| *unit != 0).chain([0]).collect()
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_field_is_cut_at_a_character() {
        let mut field = [7u16; 4];
        super::fill(&mut field, "ab🦀");
        assert_eq!(field, [b'a'.into(), b'b'.into(), 0, 0]);
        super::fill(&mut field, "a\0b");
        assert_eq!(field, [b'a'.into(), b'b'.into(), 0, 0]);
        assert_eq!(super::wide("a\0b"), [b'a'.into(), b'b'.into(), 0]);
    }
}
