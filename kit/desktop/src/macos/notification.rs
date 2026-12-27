// SPDX-License-Identifier: MIT
//! Notifications through UserNotifications (`UNUserNotificationCenter`).

use std::sync::mpsc;

use block2::RcBlock;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, Bool};
use objc2::{class, msg_send};
use objc2_foundation::{NSBundle, NSError, NSString};

use crate::Error;

#[link(name = "UserNotifications", kind = "framework")]
unsafe extern "C" {}

/// `UNAuthorizationOptionSound | UNAuthorizationOptionAlert`
const SOUND_AND_ALERT: usize = 1 << 1 | 1 << 2;

/// What went wrong, if something did.
fn failure(error: *mut NSError) -> Option<String> {
    // SAFETY: a completion handler gets a valid NSError or null, valid for the time of the call.
    unsafe { error.as_ref() }.map(|error| error.localizedDescription().to_string())
}

/// Whether the program runs from an app bundle: elsewhere UserNotifications raises an exception, and [`notify`] refuses.
fn in_an_app() -> bool {
    let bundle = NSBundle::mainBundle();
    bundle.bundleIdentifier().is_some() && bundle.bundlePath().to_string().ends_with(".app")
}

/// Shows a notification of this app. Waits until the system took it – the first time until the person has answered
/// whether the app may.
pub fn notify(title: &str, body: &str) -> Result<(), Error> {
    if !in_an_app() {
        return Err(Error::Unavailable("macOS shows notifications of programs in an app bundle alone".into()));
    }
    let (done, answer) = mpsc::channel::<Option<String>>();

    let asked = done.clone();
    let allowed = RcBlock::new(move |granted: Bool, error: *mut NSError| {
        let refused = || "notifications of this app are turned off".to_owned();
        let _ = asked.send(failure(error).or_else(|| (!granted.as_bool()).then(refused)));
    });
    // SAFETY: the program is an app (checked above), so that there is a center, a singleton that lives as long as the
    // program. The method takes the options and a block of (BOOL, NSError *), which it copies.
    let center: Retained<AnyObject> = unsafe {
        let center: Retained<AnyObject> = msg_send![class!(UNUserNotificationCenter), currentNotificationCenter];
        let _: () = msg_send![&*center, requestAuthorizationWithOptions: SOUND_AND_ALERT, completionHandler: &*allowed];
        center
    };
    wait(&answer)?;

    let taken = RcBlock::new(move |error: *mut NSError| {
        let _ = done.send(failure(error));
    });
    let request = request(title, body);
    // SAFETY: `addNotificationRequest:` takes a request and a block of (NSError *), which it copies.
    let _: () = unsafe { msg_send![&*center, addNotificationRequest: &*request, withCompletionHandler: &*taken] };
    wait(&answer)
}

/// A request to show a notification at once.
fn request(title: &str, body: &str) -> Retained<AnyObject> {
    let identifier = NSString::from_str(&unique());
    let (title, body) = (NSString::from_str(title), NSString::from_str(body));
    // SAFETY: the setters take strings and copy them; a request takes an identifier, a content and no trigger (null: at
    // once).
    unsafe {
        let content: Retained<AnyObject> = msg_send![class!(UNMutableNotificationContent), new];
        let _: () = msg_send![&*content, setTitle: &*title];
        let _: () = msg_send![&*content, setBody: &*body];
        msg_send![
            class!(UNNotificationRequest),
            requestWithIdentifier: &*identifier,
            content: &*content,
            trigger: std::ptr::null::<AnyObject>(),
        ]
    }
}

/// The outcome a completion handler sends; they run on a queue of the system, not on the thread that waits.
fn wait(answer: &mpsc::Receiver<Option<String>>) -> Result<(), Error> {
    match answer.recv() {
        Ok(None) => Ok(()),
        Ok(Some(error)) => Err(Error::System(error)),
        Err(_) => Err(Error::System("macOS gave no answer".into())),
    }
}

/// An identifier no other notification has: one with the same would be replaced.
fn unique() -> String {
    use std::sync::atomic::{AtomicU64, Ordering};
    static COUNT: AtomicU64 = AtomicU64::new(0);
    let time = std::time::UNIX_EPOCH.elapsed().unwrap_or_default().as_nanos();
    format!("{}-{time}-{}", std::process::id(), COUNT.fetch_add(1, Ordering::Relaxed))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_request_has_the_texts() {
        let (one, other) = (request("A title", "A text"), request("", ""));
        let text = |request: &AnyObject, key: &str| {
            let key = NSString::from_str(key);
            // SAFETY: a request and its content have these keys, all strings.
            let value: Retained<NSString> = unsafe { msg_send![request, valueForKeyPath: &*key] };
            value.to_string()
        };
        assert_eq!((text(&one, "content.title"), text(&one, "content.body")), ("A title".into(), "A text".into()));
        assert_ne!(text(&one, "identifier"), text(&other, "identifier"));
    }

    /// The tests run outside an app bundle, where the center of notifications would raise an exception.
    #[test]
    fn a_program_that_is_no_app() {
        assert!(matches!(notify("A title", ""), Err(Error::Unavailable(_))));
    }
}
