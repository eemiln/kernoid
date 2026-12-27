// SPDX-License-Identifier: AGPL-3.0-or-later
//! Text somebody else wrote, where a person reads it to decide something or an operator reads it in a terminal: names of
//! applications, what a device calls itself, a server's answer. It must not look like text of kernoid's own.

/// Whether a character changes how the text around it is shown instead of being shown itself: controls and line breaks,
/// what turns the direction of writing, what has no width or is blank without being a space.
pub fn is_hidden(c: char) -> bool {
    c.is_control()
        || matches!(c, '\u{ad}' | '\u{34f}' | '\u{61c}' | '\u{115f}' | '\u{1160}' | '\u{17b4}' | '\u{17b5}'
            | '\u{180b}'..='\u{180f}' | '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{206f}'
            | '\u{2800}' | '\u{3164}' | '\u{feff}' | '\u{ffa0}' | '\u{fff9}'..='\u{fffb}' | '\u{e0000}'..='\u{e0fff}')
}

/// `name` without what is hidden in it. A joiner between two characters beyond ASCII stays: Persian and Indic words are
/// written with them, and pictures of several parts.
pub fn shown(name: &str) -> String {
    let chars: Vec<char> = name.chars().collect();
    let joins = |at: usize| {
        matches!(chars[at], '\u{200c}' | '\u{200d}')
            && at.checked_sub(1).and_then(|before| chars.get(before)).is_some_and(|c| !c.is_ascii() && !is_hidden(*c))
            && chars.get(at + 1).is_some_and(|c| !c.is_ascii() && !is_hidden(*c))
    };
    chars.iter().enumerate().filter(|(at, c)| !is_hidden(**c) || joins(*at)).map(|(_, c)| c).collect()
}

/// `text` with what is hidden in it written as numbers (`\u{202e}`): nothing is lost, and nothing happens.
pub fn escaped(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        if is_hidden(c) { out.extend(c.escape_unicode()) } else { out.push(c) }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_hides_is_seen() {
        assert_eq!(shown("No\u{202e}tes\u{200b}\u{1b}"), "Notes");
        assert_eq!(shown("نرم\u{200c}افزار 👩\u{200d}💻"), "نرم\u{200c}افزار 👩\u{200d}💻");
        assert_eq!(shown("Goo\u{200d}gle\u{200d}"), "Google");
        assert_eq!(escaped("a\u{1b}[2K\u{202e}é"), "a\\u{1b}[2K\\u{202e}é");
    }
}
