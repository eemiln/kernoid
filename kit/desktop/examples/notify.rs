// SPDX-License-Identifier: MIT
//! Shows a notification: `cargo run -p kernoid-desktop --example notify -- "Title" "Text"`.

fn main() -> Result<(), kernoid_desktop::Error> {
    let mut texts = std::env::args().skip(1);
    let title = texts.next().unwrap_or_else(|| "Example".into());
    let body = texts.next().unwrap_or_else(|| "1 < 2 & 3".into());
    kernoid_desktop::Notification::new("example", &title).body(&body).icon("dialog-information").show()?;
    if cfg!(windows) {
        // It goes with the program.
        std::thread::sleep(std::time::Duration::from_secs(5));
    }
    Ok(())
}
