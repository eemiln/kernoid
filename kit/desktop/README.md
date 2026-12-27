<!-- SPDX-License-Identifier: MIT -->
# kernoid-desktop

What a program without a window toolkit wants of the desktop, on Linux, macOS and Windows.

## Notifications

```rust,no_run
# fn main() -> Result<(), kernoid_desktop::Error> {
kernoid_desktop::Notification::new("example", "Backup done").body("12 files, 3 MB").icon("example").show()?;
# Ok(())
# }
```

On Linux through `org.freedesktop.Notifications`, on Windows through the notification area. macOS shows them for programs in
an app bundle alone, and asks the person the first time.
