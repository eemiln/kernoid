// SPDX-License-Identifier: MIT
//! What an icon with a menu looks like, the same for macOS and Windows.

/// An image: red, green, blue and alpha, a byte each, `width * height * 4` bytes from the top.
#[derive(Debug)]
pub struct Image {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

impl Image {
    /// Whether the pixels are there that the size asks for – what the calls of the system rely on.
    pub(crate) fn whole(&self) -> bool {
        let bytes = u64::from(self.width) * u64::from(self.height) * 4;
        (1..=1024).contains(&self.width) && (1..=1024).contains(&self.height) && self.rgba.len() as u64 == bytes
    }
}

/// What stays as it is.
#[derive(Debug)]
pub struct Look {
    pub name: String,
    pub images: Vec<Image>,
    /// macOS colours the image itself.
    pub template: bool,
    /// Whether a click opens the menu, or is an event (Windows; on macOS it always opens the menu).
    pub menu_on_click: bool,
}

/// What can change.
#[derive(Debug, Default)]
pub struct Content {
    pub tooltip: String,
    pub entries: Vec<Entry>,
}

#[derive(Debug)]
pub enum Entry {
    Separator,
    Item { id: u32, label: String, enabled: bool, checked: Option<bool> },
    Submenu { label: String, enabled: bool, entries: Vec<Entry> },
}

/// What the person did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Event {
    /// Clicked the icon itself.
    Click,
    /// Chose the entry of this number.
    Entry(u32),
}

/// Told of every event, on the thread that has the icon.
pub type Report = Box<dyn Fn(Event) + Send + Sync>;
