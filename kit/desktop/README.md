<!-- SPDX-License-Identifier: MIT -->
# kernoid-desktop

What a program without a window toolkit wants of the desktop, on Linux, macOS and Windows: notifications, and an icon with a
menu in the menu bar or the system tray.

## Notifications

```rust,no_run
# fn main() -> Result<(), kernoid_desktop::Error> {
kernoid_desktop::Notification::new("example", "Backup done").body("12 files, 3 MB").icon("example").show()?;
# Ok(())
# }
```

On Linux through `org.freedesktop.Notifications`, on Windows through the notification area. macOS shows them for programs in
an app bundle alone, and asks the person the first time.

## The menu bar

A menu is a list of items; what choosing one means is a message of the program's own. The program shows the icon with a
`View` – tooltip and menu – and another one whenever something has changed:

```rust,no_run
use kernoid_desktop::{Error, Icon, Item, Look, Tray, View};

#[derive(Clone)]
enum Message {
    Open,
    Login,
    Quit,
}

fn view(status: &str, login: bool) -> View<Message> {
    View {
        tooltip: format!("example – {status}"),
        menu: vec![
            Item::note(status),
            Item::separator(),
            Item::new("Open", Message::Open),
            Item::check("Start at login", login, Message::Login),
            Item::separator(),
            Item::new("Quit", Message::Quit),
        ],
    }
}

fn main() -> Result<(), Error> {
    kernoid_desktop::run(|| {
        let icon = Icon::rgba(36, 36, [0; 36 * 36 * 4])?;
        let (sender, messages) = std::sync::mpsc::channel();
        let mut login = false;
        let tray = Tray::start(Look::new("example", vec![icon]).template(true), view("running", login), move |message| {
            let _ = sender.send(message);
        })?;
        for message in messages {
            match message {
                Message::Open => println!("open"),
                Message::Login => login = !login,
                Message::Quit => break,
            }
            tray.set(view("running", login));
        }
        Ok(())
    })?
}
```

- **The event loop:** `run` gives macOS the main thread, which it wants for the menu bar, and runs the program on another. On
  other systems it only calls the program. A program that has an event loop of its own – a window toolkit's – does without
  `run`: on Linux and Windows the icon has a thread of its own, on macOS it joins the loop that is there.
- **The icon** is plain pixels, so that no image library is needed: `Icon::rgba` takes red, green, blue and alpha, a byte
  each. A file of them comes from a PNG with ImageMagick, `magick icon.png -resize 36x36 -depth 8 rgba:icon-36.rgba`, and
  into the program with `include_bytes!`. macOS shows 18 points, so 36 pixels; for its menu bar a black shape with
  `Look::template(true)`. Windows and Linux take 16 to 32 pixels, sharper displays 64: give several.
- **Linux:** a StatusNotifierItem. Not every desktop has a place for one (GNOME with an extension); `Tray::visible` says
  whether there is one now, and the icon comes when a panel starts later.
- **Not here:** windows, another icon while the program runs, icons and shortcuts in the menu.

The examples `tray` and `notify` show both: `cargo run -p kernoid-desktop --example tray -- 10`.
