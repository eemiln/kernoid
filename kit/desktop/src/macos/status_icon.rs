// SPDX-License-Identifier: MIT
//! The icon in the menu bar (`NSStatusItem`) with its menu. Its objects stay on the main thread; elsewhere it is a number.

use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc;
use std::time::Duration;

use objc2::rc::{Allocated, Retained};
use objc2::runtime::{AnyObject, NSObject, Sel};
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, class, define_class, msg_send, sel};
use objc2_foundation::NSString;

use super::main_thread::on_main;
use crate::Error;
use crate::menu::{Content, Entry, Kind};
use crate::tray::{Event, Icon, Look, Report};

/// How high an image is in the menu bar, in points.
const HEIGHT: f64 = 18.0;
/// `NSVariableStatusItemLength`
const VARIABLE_LENGTH: f64 = -1.0;
/// `NSBitmapFormatAlphaNonpremultiplied`
const ALPHA_NOT_MULTIPLIED: usize = 1 << 1;
/// How long the event loop may take to come to the icon.
const START_TIME: Duration = Duration::from_secs(10);

#[repr(C)]
struct Size {
    width: f64,
    height: f64,
}

// SAFETY: `Size` has the layout of CGSize (NSSize), two doubles, and names it as Objective-C does.
unsafe impl objc2::Encode for Size {
    const ENCODING: objc2::Encoding = objc2::Encoding::Struct("CGSize", &[f64::ENCODING, f64::ENCODING]);
}

define_class!(
    // SAFETY: NSObject asks nothing of its subclasses; the class has no Drop of its own.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = Arc<Report>]
    struct Target;

    impl Target {
        /// The action of every entry; its tag is the entry's number.
        // SAFETY: an action takes the sender and returns nothing; the senders are the menu's entries.
        #[unsafe(method(chosen:))]
        fn chosen(&self, sender: &AnyObject) {
            // SAFETY: NSMenuItem has a tag, an NSInteger.
            let tag: isize = unsafe { msg_send![sender, tag] };
            if let Ok(id) = u32::try_from(tag) {
                // Of its own, so that the report may take the icon away and this object with it.
                let report = self.ivars().clone();
                report(Event::Entry(id));
            }
        }
    }
);

impl Target {
    fn new(main: MainThreadMarker, report: Arc<Report>) -> Retained<Target> {
        let target = Target::alloc(main).set_ivars(report);
        // SAFETY: NSObject's initialiser, on an object just allocated with its variable set.
        unsafe { msg_send![super(target), init] }
    }
}

/// An icon that is shown.
struct Parts {
    item: Retained<AnyObject>,
    menu: Retained<AnyObject>,
    target: Retained<Target>,
}

thread_local! {
    /// The icons, by number: on the main thread alone.
    static ICONS: RefCell<HashMap<u64, Parts>> = RefCell::default();
}

/// An icon in the menu bar; it goes when this is dropped.
#[derive(Debug)]
pub struct Shown(u64);

impl Shown {
    /// Shows the icon and waits until the event loop of the main thread has done so.
    pub fn start(look: Look<()>, content: Content, report: Report) -> Result<Shown, Error> {
        static COUNT: AtomicU64 = AtomicU64::new(0);
        if !look.icons.iter().all(Icon::whole) {
            return Err(Error::System("an image without all its pixels".into()));
        }
        let icon = Shown(COUNT.fetch_add(1, Ordering::Relaxed));
        let number = icon.0;
        let (done, shown) = mpsc::channel();
        let make = move |main| {
            let shown = Parts::new(main, &look, &content, report);
            ICONS.with_borrow_mut(|icons| icons.insert(number, shown));
            let _ = done.send(());
        };
        // Waiting for the main thread on the main thread would never end.
        match MainThreadMarker::new() {
            Some(main) => make(main),
            None => on_main(make),
        }
        // If it comes after all, `icon` is dropped by then, and takes it away again after that.
        let late = "the main thread runs no event loop of macOS (kernoid_desktop::run)";
        shown.recv_timeout(START_TIME).map(|()| icon).map_err(|_| Error::Unavailable(late.into()))
    }

    pub fn set(&self, content: Content) {
        let number = self.0;
        on_main(move |main| {
            ICONS.with_borrow(|icons| {
                if let Some(shown) = icons.get(&number) {
                    shown.set(main, &content);
                }
            });
        });
    }

    pub fn visible(&self) -> bool {
        true
    }
}

impl Drop for Shown {
    fn drop(&mut self) {
        let number = self.0;
        on_main(move |_| {
            // Out of the map first: what AppKit calls while the icon goes finds the map free.
            let shown = ICONS.with_borrow_mut(|icons| icons.remove(&number));
            drop(shown);
        });
    }
}

impl Parts {
    fn new(main: MainThreadMarker, look: &Look<()>, content: &Content, report: Report) -> Parts {
        let target = Target::new(main, Arc::new(report));
        let menu = menu("");
        // SAFETY: on the main thread; the types are those of NSStatusBar, NSStatusItem and its button. `item` is retained
        // for as long as it is shown, as the status bar asks.
        let item = unsafe {
            let bar: Retained<AnyObject> = msg_send![class!(NSStatusBar), systemStatusBar];
            let item: Retained<AnyObject> = msg_send![&*bar, statusItemWithLength: VARIABLE_LENGTH];
            let _: () = msg_send![&*item, setMenu: &*menu];
            let button: Option<Retained<AnyObject>> = msg_send![&*item, button];
            if let Some(button) = button {
                let name = NSString::from_str(&look.name);
                match image(look) {
                    Some(image) => {
                        let _: () = msg_send![&*button, setImage: &*image];
                        let _: () = msg_send![&*button, setAccessibilityLabel: &*name];
                    }
                    // Better a name than nothing.
                    None => {
                        let _: () = msg_send![&*button, setTitle: &*name];
                    }
                }
            }
            item
        };
        let shown = Parts { item, menu, target };
        shown.set(main, content);
        shown
    }

    /// Fills the menu anew – the same one, so that it changes while it is open, too.
    fn set(&self, _: MainThreadMarker, content: &Content) {
        // SAFETY: on the main thread, with the types of NSStatusItem, NSStatusBarButton and NSMenu.
        unsafe {
            let button: Option<Retained<AnyObject>> = msg_send![&*self.item, button];
            if let Some(button) = button {
                let tooltip = NSString::from_str(&content.tooltip);
                let _: () = msg_send![&*button, setToolTip: &*tooltip];
            }
            let _: () = msg_send![&*self.menu, removeAllItems];
        }
        self.fill(&self.menu, &content.entries);
    }

    fn fill(&self, menu: &AnyObject, entries: &[Entry]) {
        for Entry { id, label, kind } in entries {
            let item = match kind {
                // SAFETY: on the main thread (`fill` is called from `set` alone), as all below.
                Kind::Separator => unsafe { msg_send![class!(NSMenuItem), separatorItem] },
                Kind::Entry { enabled, checked } => {
                    let item = menu_item(label, Some(sel!(chosen:)), *enabled);
                    // SAFETY: the target is an object that has the action; an entry does not retain it, but `self` lives as
                    // long as the menu is shown. A tag is an NSInteger; the state is 1 for a check mark, 0 for none.
                    unsafe {
                        let _: () = msg_send![&*item, setTarget: &*self.target];
                        let _: () = msg_send![&*item, setTag: *id as isize];
                        let _: () = msg_send![&*item, setState: isize::from(*checked == Some(true))];
                    }
                    item
                }
                Kind::Submenu { enabled, entries } => {
                    let item = menu_item(label, None, *enabled);
                    let submenu = self::menu(label);
                    self.fill(&submenu, entries);
                    // SAFETY: a menu that is in no other entry.
                    let _: () = unsafe { msg_send![&*item, setSubmenu: &*submenu] };
                    item
                }
            };
            let item: Retained<AnyObject> = item;
            // SAFETY: an entry that is in no other menu.
            let _: () = unsafe { msg_send![menu, addItem: &*item] };
        }
    }
}

impl Drop for Parts {
    fn drop(&mut self) {
        // SAFETY: on the main thread, where `ICONS` is; `item` came from this status bar. A menu that is still open keeps its
        // entries, which do not retain their target: they go first.
        unsafe {
            let _: () = msg_send![&*self.menu, removeAllItems];
            let bar: Retained<AnyObject> = msg_send![class!(NSStatusBar), systemStatusBar];
            let _: () = msg_send![&*bar, removeStatusItem: &*self.item];
        }
    }
}

/// An empty menu whose entries are grey when they are told to, not when AppKit thinks so.
fn menu(title: &str) -> Retained<AnyObject> {
    let title = NSString::from_str(title);
    // SAFETY: called on the main thread alone, by `Parts`; NSMenu's designated initialiser with a string.
    unsafe {
        let menu: Allocated<AnyObject> = msg_send![class!(NSMenu), alloc];
        let menu: Retained<AnyObject> = msg_send![menu, initWithTitle: &*title];
        let _: () = msg_send![&*menu, setAutoenablesItems: false];
        menu
    }
}

fn menu_item(label: &str, action: Option<Sel>, enabled: bool) -> Retained<AnyObject> {
    let (label, no_key) = (NSString::from_str(label), NSString::from_str(""));
    // SAFETY: called on the main thread alone, by `Parts`; NSMenuItem's designated initialiser with a title, a selector or
    // none, and an empty key equivalent.
    unsafe {
        let item: Allocated<AnyObject> = msg_send![class!(NSMenuItem), alloc];
        let item: Retained<AnyObject> =
            msg_send![item, initWithTitle: &*label, action: action, keyEquivalent: &*no_key];
        let _: () = msg_send![&*item, setEnabled: enabled];
        item
    }
}

/// The image in all its sizes; AppKit takes the one for the display.
fn image(look: &Look<()>) -> Option<Retained<AnyObject>> {
    let first = look.icons.first()?;
    let points =
        |image: &Icon| Size { width: HEIGHT * f64::from(image.width) / f64::from(image.height), height: HEIGHT };
    // SAFETY: called on the main thread; NSImage's initialiser with a size.
    let image: Retained<AnyObject> = unsafe {
        let image: Allocated<AnyObject> = msg_send![class!(NSImage), alloc];
        msg_send![image, initWithSize: points(first)]
    };
    let colours = NSString::from_str("NSDeviceRGBColorSpace");
    for source in &look.icons {
        let (width, height) = (source.width as isize, source.height as isize);
        // SAFETY: NSBitmapImageRep's designated initialiser; without planes it allocates the pixels itself, `bytesPerRow`
        // times `height` bytes, one plane.
        let bitmap: Option<Retained<AnyObject>> = unsafe {
            let bitmap: Allocated<AnyObject> = msg_send![class!(NSBitmapImageRep), alloc];
            msg_send![
                bitmap,
                initWithBitmapDataPlanes: std::ptr::null_mut::<*mut u8>(),
                pixelsWide: width,
                pixelsHigh: height,
                bitsPerSample: 8isize,
                samplesPerPixel: 4isize,
                hasAlpha: true,
                isPlanar: false,
                colorSpaceName: &*colours,
                bitmapFormat: ALPHA_NOT_MULTIPLIED,
                bytesPerRow: width * 4,
                bitsPerPixel: 32isize,
            ]
        };
        let bitmap = bitmap?;
        // SAFETY: `bitmapData` is null or the pixels allocated above, width * 4 * height bytes – as many as `rgba` has
        // (`Icon::whole`, checked in `start`) –, which nobody else has yet.
        unsafe {
            let data: *mut u8 = msg_send![&*bitmap, bitmapData];
            if data.is_null() {
                return None;
            }
            std::ptr::copy_nonoverlapping(source.rgba.as_ptr(), data, source.rgba.len());
            let _: () = msg_send![&*bitmap, setSize: points(source)];
            let _: () = msg_send![&*image, addRepresentation: &*bitmap];
        }
    }
    // SAFETY: takes a BOOL.
    let _: () = unsafe { msg_send![&*image, setTemplate: look.template] };
    Some(image)
}
