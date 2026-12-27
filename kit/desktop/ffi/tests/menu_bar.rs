// SPDX-License-Identifier: MIT
//! The icon in the real menu bar of this Mac: shown, read, chosen from, changed and taken away, within a second. Run with
//! `KERNOID_TEST_DESKTOP=1 cargo test -p kernoid-desktop-ffi`; without a harness, since AppKit wants the main thread.

#[cfg(not(target_os = "macos"))]
fn main() {}

#[cfg(target_os = "macos")]
fn main() {
    if std::env::var_os("KERNOID_TEST_DESKTOP").is_some() {
        macos::test();
        println!("the menu bar: ok");
    }
}

#[cfg(target_os = "macos")]
mod macos {
    use std::sync::mpsc::{Receiver, channel};
    use std::time::{Duration, Instant};

    use block2::RcBlock;
    use kernoid_desktop_ffi::{Content, Entry, Event, Image, Look, StatusIcon, run};
    use objc2::rc::Retained;
    use objc2::runtime::AnyObject;
    use objc2::{class, msg_send};
    use objc2_foundation::{NSString, ns_string};

    const SOON: Duration = Duration::from_secs(10);

    fn content(status: &str, checked: bool) -> Content {
        let item = |id, label: &str, enabled, checked| Entry::Item { id, label: label.into(), enabled, checked };
        Content {
            tooltip: format!("Test: {status}"),
            entries: vec![
                item(1, status, false, None),
                Entry::Separator,
                item(3, "Start at login", true, Some(checked)),
                Entry::Submenu { label: "VM".into(), enabled: true, entries: vec![item(5, "Stop", true, None)] },
            ],
        }
    }

    /// Does `work` on the main thread and waits for what it returns.
    fn on_main<T: Send + 'static>(work: impl Fn() -> T + Send + 'static) -> T {
        let (done, result) = channel();
        let block = RcBlock::new(move || done.send(work()).unwrap());
        // SAFETY: the main queue copies the block and calls it on the main thread; what it captures is `Send`.
        unsafe {
            let queue: Retained<AnyObject> = msg_send![class!(NSOperationQueue), mainQueue];
            let _: () = msg_send![&*queue, addOperationWithBlock: &*block];
        }
        result.recv_timeout(SOON).unwrap()
    }

    /// The menus of the icons this program has in the menu bar.
    fn menus() -> Vec<Retained<AnyObject>> {
        // SAFETY: called on the main thread; only the status bar's windows have the key `statusItem`.
        unsafe {
            let app: Retained<AnyObject> = msg_send![class!(NSApplication), sharedApplication];
            let windows: Retained<AnyObject> = msg_send![&*app, windows];
            let count: usize = msg_send![&*windows, count];
            (0..count)
                .filter_map(|at| {
                    let window: Retained<AnyObject> = msg_send![&*windows, objectAtIndex: at];
                    if !window.class().name().to_string_lossy().contains("StatusBar") {
                        return None;
                    }
                    let item: Option<Retained<AnyObject>> = msg_send![&*window, valueForKey: ns_string!("statusItem")];
                    msg_send![&*item?, menu]
                })
                .collect()
        }
    }

    fn lines(menu: &AnyObject) -> Vec<String> {
        // SAFETY: called on the main thread with an NSMenu.
        unsafe {
            let count: isize = msg_send![menu, numberOfItems];
            (0..count)
                .flat_map(|at| {
                    let item: Retained<AnyObject> = msg_send![menu, itemAtIndex: at];
                    let title: Retained<NSString> = msg_send![&*item, title];
                    let (separator, enabled): (bool, bool) =
                        (msg_send![&*item, isSeparatorItem], msg_send![&*item, isEnabled]);
                    let state: isize = msg_send![&*item, state];
                    let submenu: Option<Retained<AnyObject>> = msg_send![&*item, submenu];
                    let mark = if state == 1 { " [x]" } else { "" };
                    let grey = if enabled || separator { "" } else { " (grey)" };
                    let line = if separator { "---".to_owned() } else { format!("{title}{mark}{grey}") };
                    let below = submenu.map(|menu| lines(&menu)).unwrap_or_default();
                    std::iter::once(line).chain(below.into_iter().map(|line| format!("  {line}"))).collect::<Vec<_>>()
                })
                .collect()
        }
    }

    fn shown() -> Vec<Vec<String>> {
        on_main(|| menus().iter().map(|menu| lines(menu)).collect())
    }

    fn press(submenu: Option<isize>, at: isize) {
        on_main(move || {
            let menu = menus().remove(0);
            // SAFETY: on the main thread, with an NSMenu and places that it has.
            unsafe {
                let menu: Retained<AnyObject> = match submenu {
                    Some(at) => {
                        let item: Retained<AnyObject> = msg_send![&*menu, itemAtIndex: at];
                        msg_send![&*item, submenu]
                    }
                    None => menu,
                };
                let _: () = msg_send![&*menu, performActionForItemAtIndex: at];
            }
        });
    }

    pub fn test() {
        assert!(std::thread::spawn(|| run(|| ())).join().unwrap().is_err(), "not on the main thread");
        let result = run(|| {
            let (report, events): (_, Receiver<Event>) = channel();
            let image = || Image { width: 36, height: 36, rgba: [0, 0, 0, 255].repeat(36 * 36) };
            let look = |images| Look { name: "test".into(), images, template: true, menu_on_click: true };
            let short = Image { width: 36, height: 36, rgba: vec![0; 4] };
            assert!(StatusIcon::show(look(vec![short]), content("", false), Box::new(|_| {})).is_err());

            let report = Box::new(move |event| report.send(event).unwrap());
            let icon = StatusIcon::show(look(vec![image()]), content("starting", false), report).unwrap();
            assert_eq!(shown(), [["starting (grey)", "---", "Start at login", "VM", "  Stop"]]);
            press(None, 2);
            assert_eq!(events.recv_timeout(SOON), Ok(Event::Entry(3)));
            press(Some(3), 0);
            assert_eq!(events.recv_timeout(SOON), Ok(Event::Entry(5)));
            icon.set(content("running", true));
            assert_eq!(shown(), [["running (grey)", "---", "Start at login [x]", "VM", "  Stop"]]);
            drop(icon);
            // AppKit lets go of the icon's window some turns of its loop later.
            let start = Instant::now();
            while !shown().is_empty() {
                assert!(start.elapsed() < SOON, "the icon stayed");
                std::thread::sleep(Duration::from_millis(20));
            }
            7
        });
        assert_eq!(result, Ok(7));
        // The loop runs again, and a panic of the program ends it, too.
        assert_eq!(run(|| 8), Ok(8));
        let panicked = std::panic::catch_unwind(|| run(|| panic!("as the test wants it")));
        assert!(panicked.is_err());
    }
}
