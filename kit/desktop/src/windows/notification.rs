// SPDX-License-Identifier: MIT
//! Notifications through the notification area, which Windows 10 and later show as toasts: they need an icon there, which
//! is present as long as the notification is.

use std::sync::mpsc;

use windows_sys::Win32::UI::Shell::{
    NIF_ICON, NIF_INFO, NIF_MESSAGE, NIF_TIP, NIIF_INFO, NIM_ADD, NIM_DELETE, NIM_MODIFY, NIN_BALLOONHIDE,
    NIN_BALLOONTIMEOUT, NIN_BALLOONUSERCLICK,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{IDI_INFORMATION, LoadIconW, SetTimer, WM_DESTROY, WM_TIMER};

use super::fill;
use super::window::{self, FROM_ICON};
use crate::Error;

/// After this the icon goes, should Windows not say that the notification has.
const LONGEST_MS: u32 = 60_000;

/// Shows a notification of `app`; returns when Windows has taken it.
pub fn notify(app: &str, title: &str, body: &str) -> Result<(), Error> {
    let (app, title, body) = (app.to_owned(), title.to_owned(), body.to_owned());
    let (done, answer) = mpsc::channel();
    let show = move || {
        let handler = |window, message, _, lparam: isize| match message {
            FROM_ICON => {
                // Without NIM_SETVERSION the event is the whole of lParam.
                if matches!(lparam as u32, NIN_BALLOONHIDE | NIN_BALLOONTIMEOUT | NIN_BALLOONUSERCLICK) {
                    window::destroy(window);
                }
                true
            }
            WM_TIMER => {
                window::destroy(window);
                true
            }
            WM_DESTROY => {
                window::tell(NIM_DELETE, &window::icon_data(window));
                true
            }
            _ => false,
        };
        let failed = done.clone();
        let result = window::run(Box::new(handler), |window| {
            let mut data = window::icon_data(window);
            data.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
            // SAFETY: an icon of the system, by its number; it is shared and not to be destroyed.
            data.hIcon = unsafe { LoadIconW(std::ptr::null_mut(), IDI_INFORMATION) };
            fill(&mut data.szTip, &app);
            let mut taken = window::tell(NIM_ADD, &data);
            if taken {
                data.uFlags = NIF_INFO;
                data.dwInfoFlags = NIIF_INFO;
                fill(&mut data.szInfoTitle, &title);
                // An empty text would take the notification away instead of showing it.
                fill(&mut data.szInfo, if body.is_empty() { " " } else { &body });
                taken = window::tell(NIM_MODIFY, &data);
            }
            let _ = done.send(if taken { Ok(()) } else { Err("the notification area did not take it".to_owned()) });
            if taken {
                // SAFETY: a timer of this thread's window, without a procedure: it comes as WM_TIMER.
                unsafe { SetTimer(window, 1, LONGEST_MS, None) };
            } else {
                window::destroy(window);
            }
        });
        if let Err(error) = result {
            let _ = failed.send(Err(error));
        }
    };
    let thread = std::thread::Builder::new().name("notification".into()).spawn(show);
    thread.map_err(|e| Error::System(e.to_string()))?;
    answer.recv().unwrap_or_else(|_| Err("no answer from the notification area".into())).map_err(Error::System)
}
