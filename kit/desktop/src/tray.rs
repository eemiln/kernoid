// SPDX-License-Identifier: MIT
//! The icon in the menu bar or the system tray.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use crate::menu::{Item, Table};
use crate::{Error, platform};

/// An image as plain pixels: red, green, blue and alpha, a byte each, line by line from the top – alpha not multiplied in.
#[derive(Clone, PartialEq, Eq)]
pub struct Icon {
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) rgba: Vec<u8>,
}

impl std::fmt::Debug for Icon {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Icon({} × {})", self.width, self.height)
    }
}

impl Icon {
    /// An image of `width` × `height` pixels, at most 1024 each way.
    pub fn rgba(width: u32, height: u32, pixels: impl Into<Vec<u8>>) -> Result<Icon, Error> {
        let icon = Icon { width, height, rgba: pixels.into() };
        if icon.whole() { Ok(icon) } else { Err(Error::Icon { width, height, bytes: icon.rgba.len() }) }
    }

    /// Whether the pixels are there that the size asks for – what the calls of macOS and Windows rely on, which ask again.
    pub(crate) fn whole(&self) -> bool {
        let sides = 1..=1024;
        let bytes = u64::from(self.width) * u64::from(self.height) * 4;
        sides.contains(&self.width) && sides.contains(&self.height) && self.rgba.len() as u64 == bytes
    }
}

/// What of the icon stays as it is.
#[derive(Debug, Clone)]
pub struct Look<M> {
    pub(crate) name: String,
    pub(crate) icons: Vec<Icon>,
    pub(crate) template: bool,
    click: Option<M>,
}

impl<M> Look<M> {
    /// The icon of the program `name`. `icons` is one picture in one size or several; the system takes what fits – about 16
    /// to 32 pixels on Windows and Linux; on macOS 18 points high, so 36 pixels.
    pub fn new(name: &str, icons: Vec<Icon>) -> Look<M> {
        Look { name: name.into(), icons, template: false, click: None }
    }

    /// Whether only the icon's shape counts and macOS colours it as the menu bar is, light or dark. For a black icon.
    #[must_use]
    pub fn template(mut self, template: bool) -> Look<M> {
        self.template = template;
        self
    }

    /// The message of a click on the icon itself, on Linux and Windows; the menu then opens with the other button. Without
    /// it, and always on macOS, a click opens the menu.
    #[must_use]
    pub fn on_click(mut self, message: M) -> Look<M> {
        self.click = Some(message);
        self
    }
}

/// What the icon shows now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct View<M> {
    /// The text that appears when the pointer rests on the icon.
    pub tooltip: String,
    pub menu: Vec<Item<M>>,
}

/// What the person did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Event {
    /// Clicked the icon itself.
    #[cfg_attr(target_os = "macos", allow(dead_code, reason = "a click always opens the menu there"))]
    Click,
    /// Chose the entry of this number.
    Entry(u32),
}

/// Where a platform reports events.
pub(crate) type Report = Box<dyn Fn(Event) + Send + Sync>;

/// An icon in the menu bar (macOS) or the system tray (Windows, Linux) with a menu. Dropping it takes the icon away.
///
/// - **Linux:** a StatusNotifierItem with a menu over D-Bus: KDE, Xfce, Cinnamon, waybar and others; GNOME with the extension
///   AppIndicator. The icon also comes when the panel starts later or starts again.
/// - **macOS:** needs the main thread's event loop, which [`crate::run`] provides for programs without one.
/// - **Windows:** an icon in the notification area, from a thread of its own.
#[derive(Debug)]
#[must_use = "dropping it takes the icon away"]
pub struct Tray<M> {
    shown: platform::Shown,
    table: Arc<Mutex<Table<M>>>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl<M: Clone + Send + 'static> Tray<M> {
    /// Shows the icon. `chosen` gets the message of each entry the person chooses; it runs on the thread that serves the icon
    /// – on macOS the main one – and should only pass the message on.
    pub fn start(look: Look<M>, view: View<M>, chosen: impl FnMut(M) + Send + 'static) -> Result<Tray<M>, Error> {
        let Look { name, icons, template, click } = look;
        let mut table = Table::default();
        let content = table.replace(view.tooltip, view.menu).cloned().unwrap_or_default();
        let table = Arc::new(Mutex::new(table));
        let look = Look { name, icons, template, click: click.as_ref().map(|_| ()) };
        let (messages, handler) = (table.clone(), Mutex::new((click, chosen)));
        let report = move |event| {
            let mut handler = lock(&handler);
            let (click, chosen) = &mut *handler;
            let message = match event {
                Event::Click => click.clone(),
                Event::Entry(id) => lock(&messages).message(id),
            };
            if let Some(message) = message {
                chosen(message);
            }
        };
        Ok(Tray { shown: platform::Shown::start(look, content, Box::new(report))?, table })
    }

    /// Shows another tooltip and menu; nothing happens when they look as before. A menu that is open changes on Linux and
    /// macOS, on Windows the next time it opens.
    pub fn set(&self, view: View<M>) {
        // Held until the system has it, so that two threads' views arrive in the order the table has them.
        let mut table = lock(&self.table);
        if let Some(content) = table.replace(view.tooltip, view.menu).cloned() {
            self.shown.set(content);
        }
    }

    /// Whether there is a place that shows the icon now. On Linux a desktop may have none, or its panel may be starting;
    /// a program that hides its window behind the icon asks this first. On macOS and Windows it is there.
    pub fn visible(&self) -> bool {
        self.shown.visible()
    }
}

impl Look<()> {
    /// Whether a click on the icon is an event, or opens the menu.
    #[cfg_attr(target_os = "macos", allow(dead_code, reason = "a click always opens the menu there"))]
    pub(crate) fn clicks(&self) -> bool {
        self.click.is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_icon_has_its_pixels() {
        assert!(Icon::rgba(2, 1, [0u8; 8]).is_ok());
        for (width, height, bytes) in [(2, 1, 7), (0, 1, 0), (2000, 1, 8000), (65536, 65536, 0)] {
            assert!(matches!(Icon::rgba(width, height, vec![0; bytes]), Err(Error::Icon { .. })));
        }
    }

    /// The modules with unsafe code do not rely on [`Icon::rgba`] for the pixels they copy.
    #[cfg(any(target_os = "macos", windows))]
    #[test]
    fn an_icon_without_its_pixels_is_not_shown() {
        let short = Icon { width: 36, height: 36, rgba: vec![0; 4] };
        let shown = platform::Shown::start(Look::new("test", vec![short]), Default::default(), Box::new(|_| {}));
        assert!(matches!(shown, Err(Error::System(_))));
    }
}
