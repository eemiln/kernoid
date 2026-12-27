// SPDX-License-Identifier: MIT
//! The app's icon in the menu bar or the notification area, on kernoid-desktop. Flutter has the main thread and its event
//! loop; on macOS the icon joins that loop, on Linux and Windows it has a thread of its own.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use flutter_rust_bridge::frb;
use kernoid_desktop::{Error, Icon, Item, Look, Tray, View};

use super::kernoid::KernoidError;
use crate::frb_generated::StreamSink;

/// A picture as pixels: red, green, blue and alpha – not multiplied in –, a byte each, line by line from the top.
#[derive(Debug)]
pub struct TrayImage {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// A line of the menu.
#[derive(Debug)]
pub struct TrayEntry {
    /// What [`TrayIcon::chosen`] says when it is chosen; without one it is a line between groups.
    pub id: Option<String>,
    pub label: String,
}

type Chosen = Arc<Mutex<Option<StreamSink<String>>>>;

/// An icon with a menu, there until [`TrayIcon::remove`].
#[frb(opaque)]
pub struct TrayIcon {
    tray: Mutex<Option<Tray<String>>>,
    chosen: Chosen,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn error(error: Error) -> KernoidError {
    KernoidError { unauthorized: false, message: error.to_string() }
}

fn view(tooltip: String, entries: Vec<TrayEntry>) -> View<String> {
    let item = |TrayEntry { id, label }| id.map_or_else(Item::separator, |id| Item::new(label, id));
    View { tooltip, menu: entries.into_iter().map(item).collect() }
}

impl TrayIcon {
    /// Shows the icon of the program `name`: `images` is one picture in several sizes, of which the system takes what fits.
    pub fn start(
        name: String,
        tooltip: String,
        images: Vec<TrayImage>,
        entries: Vec<TrayEntry>,
    ) -> Result<TrayIcon, KernoidError> {
        let icons = images.into_iter().map(|image| Icon::rgba(image.width, image.height, image.rgba));
        let icons = icons.collect::<Result<_, _>>().map_err(error)?;
        let chosen = Chosen::default();
        let sink = chosen.clone();
        let tray = Tray::start(Look::new(&name, icons), view(tooltip, entries), move |id| {
            if let Some(sink) = &*lock(&sink) {
                // Dart no longer listens: nobody to tell.
                let _ = sink.add(id);
            }
        });
        Ok(TrayIcon { tray: Mutex::new(Some(tray.map_err(error)?)), chosen })
    }

    /// The ids of the entries the person chooses from now on, for one listener.
    pub fn chosen(&self, sink: StreamSink<String>) {
        *lock(&self.chosen) = Some(sink);
    }

    /// Whether there is a place that shows the icon now: a desktop on Linux may have none.
    #[frb(sync)]
    pub fn visible(&self) -> bool {
        lock(&self.tray).as_ref().is_some_and(Tray::visible)
    }

    /// Takes the icon away.
    pub fn remove(&self) {
        let tray = lock(&self.tray).take();
        drop(tray);
        *lock(&self.chosen) = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_menu() {
        let entry = |id: Option<&str>, label: &str| TrayEntry { id: id.map(Into::into), label: label.into() };
        let shown =
            view("kernoid".into(), vec![entry(Some("open"), "Open"), entry(None, ""), entry(Some("quit"), "Quit")]);
        assert_eq!(shown.tooltip, "kernoid");
        assert_eq!(shown.menu, [Item::new("Open", "open".into()), Item::separator(), Item::new("Quit", "quit".into())]);
    }

    #[test]
    fn a_picture_without_its_pixels() {
        let image = TrayImage { width: 2, height: 2, rgba: vec![0; 3] };
        assert!(TrayIcon::start("test".into(), String::new(), vec![image], vec![]).is_err());
    }
}
