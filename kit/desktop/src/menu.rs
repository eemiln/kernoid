// SPDX-License-Identifier: MIT
//! The menu as a program writes it, and as the systems get it: entries with numbers, and which message each stands for.

use std::collections::BTreeMap;

/// A line of a menu. What a click means is a message `M` of the program's own.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Item<M>(Line<M>);

#[derive(Debug, Clone, PartialEq, Eq)]
enum Line<M> {
    Separator,
    Entry { label: String, enabled: bool, checked: Option<bool>, message: Option<M> },
    Submenu { label: String, enabled: bool, items: Vec<Item<M>> },
}

impl<M> Item<M> {
    /// An entry that sends `message` when it is chosen.
    pub fn new(label: impl Into<String>, message: M) -> Item<M> {
        Item(Line::Entry { label: label.into(), enabled: true, checked: None, message: Some(message) })
    }

    /// An entry with a check mark, there or not. Choosing it sends `message` and leaves the mark: the program shows the
    /// menu anew with what holds then.
    pub fn check(label: impl Into<String>, checked: bool, message: M) -> Item<M> {
        Item(Line::Entry { label: label.into(), enabled: true, checked: Some(checked), message: Some(message) })
    }

    /// A line that only informs: grey, not to be chosen.
    pub fn note(label: impl Into<String>) -> Item<M> {
        Item(Line::Entry { label: label.into(), enabled: false, checked: None, message: None })
    }

    /// A menu in the menu.
    pub fn submenu(label: impl Into<String>, items: Vec<Item<M>>) -> Item<M> {
        Item(Line::Submenu { label: label.into(), enabled: true, items })
    }

    /// A line between groups of entries.
    pub fn separator() -> Item<M> {
        Item(Line::Separator)
    }

    /// Whether it can be chosen now, or opened; otherwise it is grey.
    #[must_use]
    pub fn enabled(mut self, on: bool) -> Item<M> {
        if let Line::Entry { enabled, .. } | Line::Submenu { enabled, .. } = &mut self.0 {
            *enabled = on;
        }
        self
    }
}

/// A line as the systems get it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Entry {
    /// Above zero and below 2³¹, as D-Bus' menus have it.
    pub id: u32,
    pub label: String,
    pub kind: Kind,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Kind {
    Separator,
    Entry { enabled: bool, checked: Option<bool> },
    Submenu { enabled: bool, entries: Vec<Entry> },
}

/// Everything shown that can change.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Content {
    pub tooltip: String,
    pub entries: Vec<Entry>,
}

/// The menu now shown, and the message of each entry that can be chosen.
#[derive(Debug)]
pub(crate) struct Table<M> {
    last: u32,
    content: Content,
    messages: BTreeMap<u32, M>,
}

impl<M> Default for Table<M> {
    fn default() -> Self {
        Table { last: 0, content: Content::default(), messages: BTreeMap::new() }
    }
}

impl<M: Clone> Table<M> {
    /// Takes a new menu. A line that stays – same place, same kind, same label – keeps its number, any other gets one that
    /// was not used before: a click on a menu that is still open from before means what the person read, or nothing. Returns
    /// what is to be shown, or nothing if it looks as before.
    pub fn replace(&mut self, tooltip: String, items: Vec<Item<M>>) -> Option<&Content> {
        self.messages.clear();
        let old = std::mem::take(&mut self.content);
        let entries = self.number(&old.entries, items);
        self.content = Content { tooltip, entries };
        (self.content != old).then_some(&self.content)
    }

    fn number(&mut self, old: &[Entry], items: Vec<Item<M>>) -> Vec<Entry> {
        let number = |(at, Item(line)): (usize, Item<M>)| {
            let before = old.get(at);
            let mut id = |label: &str, same: fn(&Kind) -> bool| match before {
                Some(entry) if entry.label == label && same(&entry.kind) => entry.id,
                _ => {
                    self.last = if self.last < i32::MAX as u32 { self.last + 1 } else { 1 };
                    self.last
                }
            };
            match line {
                Line::Separator => {
                    let id = id("", |kind| matches!(kind, Kind::Separator));
                    Entry { id, label: String::new(), kind: Kind::Separator }
                }
                Line::Entry { label, enabled, checked, message } => {
                    let id = id(&label, |kind| matches!(kind, Kind::Entry { .. }));
                    if let Some(message) = message.filter(|_| enabled) {
                        self.messages.insert(id, message);
                    }
                    Entry { id, label, kind: Kind::Entry { enabled, checked } }
                }
                Line::Submenu { label, enabled, items } => {
                    let id = id(&label, |kind| matches!(kind, Kind::Submenu { .. }));
                    let below = match before.map(|entry| &entry.kind) {
                        Some(Kind::Submenu { entries, .. }) => entries.as_slice(),
                        _ => &[],
                    };
                    Entry { id, label, kind: Kind::Submenu { enabled, entries: self.number(below, items) } }
                }
            }
        };
        items.into_iter().enumerate().map(number).collect()
    }

    /// What a click on an entry means now; nothing for one that is gone or grey.
    pub fn message(&self, id: u32) -> Option<M> {
        self.messages.get(&id).cloned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ids(entries: &[Entry]) -> Vec<u32> {
        entries
            .iter()
            .flat_map(|entry| {
                let below = if let Kind::Submenu { entries, .. } = &entry.kind { ids(entries) } else { vec![] };
                [vec![entry.id], below].concat()
            })
            .collect()
    }

    #[test]
    fn numbers_and_messages() {
        let menu = |status: &str, open: bool, login: bool| {
            vec![
                Item::note(status),
                Item::separator(),
                Item::new("Open", "open").enabled(open),
                Item::submenu("VM", vec![Item::new("Stop", "stop")]),
                Item::check("Start at login", login, "login"),
            ]
        };
        let mut table = Table::default();
        assert_eq!(
            ids(&table.replace("a".into(), menu("starting", false, false)).unwrap().entries),
            [1, 2, 3, 4, 5, 6]
        );
        assert_eq!((table.message(1), table.message(3), table.message(5)), (None, None, Some("stop")));
        // The status is another line now; what stays keeps its number.
        let content = table.replace("b".into(), menu("running", true, true)).unwrap().clone();
        assert_eq!(ids(&content.entries), [7, 2, 3, 4, 5, 6]);
        assert_eq!(content.tooltip, "b");
        assert_eq!(content.entries[4].kind, Kind::Entry { enabled: true, checked: Some(true) });
        assert_eq!((table.message(3), table.message(6)), (Some("open"), Some("login")));
        assert!(table.replace("b".into(), menu("running", true, true)).is_none());
        // The same label for something else: the click means what is there now.
        table.replace("b".into(), vec![Item::new("Open", "other")]);
        assert_eq!((table.message(8), table.message(3), table.message(5)), (Some("other"), None, None));
    }

    #[test]
    fn numbers_stay_below_two_to_the_31() {
        let mut table = Table { last: i32::MAX as u32, ..Table::default() };
        assert_eq!(table.replace(String::new(), vec![Item::new("a", ())]).unwrap().entries[0].id, 1);
    }
}
