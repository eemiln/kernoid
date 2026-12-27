// SPDX-License-Identifier: MIT
//! AppKit belongs to the main thread: its event loop, and work for it from other threads.

use std::cell::Cell;

use block2::{Block, RcBlock};
use objc2::rc::{Retained, autoreleasepool};
use objc2::runtime::AnyObject;
use objc2::{MainThreadMarker, class, msg_send};

use crate::Error;

#[link(name = "AppKit", kind = "framework")]
unsafe extern "C" {}

/// `NSApplicationActivationPolicyAccessory`: no icon in the Dock, no menu of its own.
const ACCESSORY: isize = 1;
/// `NSEventTypeApplicationDefined`
const APPLICATION_DEFINED: usize = 15;

#[repr(C)]
struct Point {
    x: f64,
    y: f64,
}

// SAFETY: `Point` has the layout of CGPoint (NSPoint), two doubles, and names it as Objective-C does.
unsafe impl objc2::Encode for Point {
    const ENCODING: objc2::Encoding = objc2::Encoding::Struct("CGPoint", &[f64::ENCODING, f64::ENCODING]);
}

/// Does `work` on the main thread when its event loop comes to it, in the order this is called, without waiting – also when
/// this is the main thread: what a menu's entry does may take away the menu it is called from.
pub fn on_main(work: impl FnOnce(MainThreadMarker) + Send + 'static) {
    let work = Cell::new(Some(work));
    let block = RcBlock::new(move || {
        if let (Some(work), Some(main)) = (work.take(), MainThreadMarker::new()) {
            autoreleasepool(|_| work(main));
        }
    });
    let block: &Block<dyn Fn()> = &block;
    // SAFETY: the main queue is a singleton that takes operations from any thread; it copies the block, which owns what it
    // needs and is `Send` in all it captures, and calls it once, on the main thread.
    unsafe {
        let queue: Retained<AnyObject> = msg_send![class!(NSOperationQueue), mainQueue];
        let _: () = msg_send![&*queue, addOperationWithBlock: block];
    }
}

/// The application, made when there is none.
fn application(_: MainThreadMarker) -> Retained<AnyObject> {
    // SAFETY: a singleton that lives as long as the program; on the main thread, as AppKit wants it.
    unsafe { msg_send![class!(NSApplication), sharedApplication] }
}

/// Runs `program` on a thread of its own and the application's event loop on this one, the main thread, until it returns.
pub fn run<T: Send>(program: impl FnOnce() -> T + Send) -> Result<T, Error> {
    let main = MainThreadMarker::new()
        .ok_or_else(|| Error::Unavailable("the event loop of macOS runs on the main thread alone".into()))?;
    let app = application(main);
    // SAFETY: on the main thread; the method takes an NSInteger and returns a BOOL.
    let _: bool = unsafe { msg_send![&*app, setActivationPolicy: ACCESSORY] };

    /// Ends the event loop, also when the program panics.
    struct End;
    impl Drop for End {
        fn drop(&mut self) {
            on_main(stop);
        }
    }

    let result = std::thread::scope(|scope| {
        let program = scope.spawn(|| {
            let _end = End;
            program()
        });
        // SAFETY: on the main thread. `stop` comes over the main queue, which nothing serves before the loop runs, so that
        // it cannot come too early.
        let _: () = unsafe { msg_send![&*app, run] };
        program.join()
    });
    result.or_else(|panic| std::panic::resume_unwind(panic))
}

fn stop(main: MainThreadMarker) {
    let app = application(main);
    // SAFETY: on the main thread. `stop:` takes any sender; the loop ends after the next event, so one is posted: of the
    // kind for programs, with zeros in every field as the method's types have them.
    unsafe {
        let _: () = msg_send![&*app, stop: std::ptr::null::<AnyObject>()];
        let event: Option<Retained<AnyObject>> = msg_send![
            class!(NSEvent),
            otherEventWithType: APPLICATION_DEFINED,
            location: Point { x: 0.0, y: 0.0 },
            modifierFlags: 0usize,
            timestamp: 0f64,
            windowNumber: 0isize,
            context: std::ptr::null::<AnyObject>(),
            subtype: 0i16,
            data1: 0isize,
            data2: 0isize,
        ];
        if let Some(event) = event {
            let _: () = msg_send![&*app, postEvent: &*event, atStart: true];
        }
    }
}
