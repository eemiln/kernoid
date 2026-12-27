// SPDX-License-Identifier: MIT
//! macOS and Windows: their interfaces, through kernoid-desktop-ffi.

use kernoid_desktop_ffi as ffi;

use crate::Error;
use crate::menu::{Content, Entry, Kind};
use crate::tray::{Event, Look, Report};

#[derive(Debug)]
pub struct Shown(ffi::StatusIcon);

impl Shown {
    pub fn start(look: Look<()>, content: Content, report: Report) -> Result<Shown, Error> {
        let clicks = look.clicks();
        let image = |icon: crate::Icon| ffi::Image { width: icon.width, height: icon.height, rgba: icon.rgba };
        let look = ffi::Look {
            name: look.name,
            images: look.icons.into_iter().map(image).collect(),
            template: look.template,
            menu_on_click: !clicks,
        };
        let report = move |event| {
            report(match event {
                ffi::Event::Click => Event::Click,
                ffi::Event::Entry(id) => Event::Entry(id),
            });
        };
        ffi::StatusIcon::show(look, convert(content), Box::new(report)).map(Shown).map_err(Error::System)
    }

    pub fn set(&self, content: Content) {
        self.0.set(convert(content));
    }

    pub fn visible(&self) -> bool {
        self.0.visible()
    }
}

fn convert(content: Content) -> ffi::Content {
    ffi::Content { tooltip: content.tooltip, entries: content.entries.into_iter().map(entry).collect() }
}

fn entry(entry: Entry) -> ffi::Entry {
    let Entry { id, label, kind } = entry;
    match kind {
        Kind::Separator => ffi::Entry::Separator,
        Kind::Entry { enabled, checked } => ffi::Entry::Item { id, label, enabled, checked },
        Kind::Submenu { enabled, entries } => {
            ffi::Entry::Submenu { label, enabled, entries: entries.into_iter().map(self::entry).collect() }
        }
    }
}
