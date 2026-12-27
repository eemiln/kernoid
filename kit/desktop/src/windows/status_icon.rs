// SPDX-License-Identifier: MIT
//! The icon in the notification area with its menu, served by a thread with a hidden window.

use std::cell::Cell;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, mpsc};
use std::thread::JoinHandle;

use windows_sys::Win32::Foundation::{HWND, LPARAM};
use windows_sys::Win32::UI::Shell::{
    NIF_ICON, NIF_MESSAGE, NIF_SHOWTIP, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_MODIFY, NIM_SETVERSION, NIN_SELECT,
    NOTIFYICON_VERSION_4, NOTIFYICONDATAW, NOTIFYICONDATAW_0,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreateIcon, CreatePopupMenu, DestroyIcon, DestroyMenu, GetSystemMetrics, HICON, HMENU, MF_CHECKED,
    MF_GRAYED, MF_POPUP, MF_SEPARATOR, MF_STRING, PostMessageW, RegisterWindowMessageW, SM_CXSMICON,
    SetForegroundWindow, TPM_NONOTIFY, TPM_RETURNCMD, TPM_RIGHTBUTTON, TrackPopupMenu, WM_APP, WM_CONTEXTMENU,
    WM_DESTROY, WM_NULL,
};

use super::window::{self, FROM_ICON};
use super::{fill, wide};
use crate::Error;
use crate::menu::{Content, Entry, Kind};
use crate::tray::{Event, Icon, Look, Report};

/// The content has changed.
const CHANGED: u32 = WM_APP + 2;
/// The icon is to go.
const CLOSE: u32 = WM_APP + 3;
/// `NIN_KEYSELECT`: the icon chosen with the keyboard.
const KEY_SELECT: u32 = NIN_SELECT + 1;

/// An icon in the notification area; it goes when this is dropped.
#[derive(Debug)]
pub struct Shown {
    shared: Arc<Shared>,
    /// The window, a handle as a number: messages may be posted to it from any thread.
    window: isize,
    thread: Option<JoinHandle<()>>,
}

#[derive(Debug)]
struct Shared {
    content: Mutex<Content>,
    visible: AtomicBool,
}

impl Shared {
    fn content(&self) -> MutexGuard<'_, Content> {
        self.content.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Shown {
    /// Shows the icon – or, before there is a taskbar, as soon as there is one.
    pub fn start(look: Look<()>, content: Content, report: Report) -> Result<Shown, Error> {
        if !look.icons.iter().all(Icon::whole) {
            return Err(Error::System("an image without all its pixels".into()));
        }
        let shared = Arc::new(Shared { content: Mutex::new(content), visible: AtomicBool::new(false) });
        let (opened, window) = mpsc::channel();
        let served = shared.clone();
        let serve = move || {
            let failed = opened.clone();
            if let Err(error) = serve(look, served, report, opened) {
                let _ = failed.send(Err(error));
            }
        };
        let thread = std::thread::Builder::new().name("tray".into()).spawn(serve);
        let thread = thread.map_err(|e| Error::System(e.to_string()))?;
        let window =
            window.recv().unwrap_or_else(|_| Err("the thread of the icon ended".into())).map_err(Error::System)?;
        Ok(Shown { shared, window, thread: Some(thread) })
    }

    pub fn set(&self, content: Content) {
        *self.shared.content() = content;
        self.post(CHANGED);
    }

    pub fn visible(&self) -> bool {
        self.shared.visible.load(Ordering::Relaxed)
    }

    fn post(&self, message: u32) {
        // SAFETY: posts to the queue of the window's thread; the call fails if the window is gone.
        unsafe { PostMessageW(self.window as HWND, message, 0, 0) };
    }
}

impl Drop for Shown {
    fn drop(&mut self) {
        self.post(CLOSE);
        // Waited for, so that no icon stays behind when the program ends next – but not by the thread itself.
        if let Some(thread) = self.thread.take().filter(|thread| thread.thread().id() != std::thread::current().id()) {
            let _ = thread.join();
        }
    }
}

/// The icon as its thread has it.
struct Served {
    look: Look<()>,
    icon: HICON,
    shared: Arc<Shared>,
    report: Report,
    /// A menu is open: its own loop handles messages, also those of the icon.
    open: Cell<bool>,
}

/// Opens the window, tells `opened` of it, and serves the icon until it is to go.
fn serve(
    look: Look<()>,
    shared: Arc<Shared>,
    report: Report,
    opened: mpsc::Sender<Result<isize, String>>,
) -> Result<(), String> {
    let icon = picture(&look.icons);
    let name = wide("TaskbarCreated");
    // SAFETY: a zero-ended string that lives through the call.
    let taskbar_created = unsafe { RegisterWindowMessageW(name.as_ptr()) };
    let served = Served { look, icon, shared, report, open: Cell::new(false) };
    let served = std::rc::Rc::new(served);
    let handler = {
        let served = served.clone();
        move |window: HWND, message: u32, wparam: usize, lparam: LPARAM| {
            match message {
                FROM_ICON => served.event(window, wparam, lparam),
                CHANGED => {
                    let mut data = window::icon_data(window);
                    data.uFlags = NIF_TIP | NIF_SHOWTIP;
                    fill(&mut data.szTip, &served.shared.content().tooltip);
                    window::tell(NIM_MODIFY, &data);
                }
                CLOSE => window::destroy(window),
                // The icon goes with the window; the thread's loop ends after this (`window::run`).
                WM_DESTROY => {
                    window::tell(NIM_DELETE, &window::icon_data(window));
                }
                // The taskbar has started, or started again, and knows no icon.
                message if message == taskbar_created && message != 0 => served.add(window),
                _ => return false,
            }
            true
        }
    };
    let result = window::run(Box::new(handler), |window| {
        served.add(window);
        let _ = opened.send(Ok(window as isize));
    });
    if !served.icon.is_null() {
        // SAFETY: made by `picture`, and no longer shown.
        unsafe { DestroyIcon(served.icon) };
    }
    result
}

impl Served {
    fn add(&self, window: HWND) {
        let mut data: NOTIFYICONDATAW = window::icon_data(window);
        data.uFlags = NIF_MESSAGE | NIF_TIP | NIF_SHOWTIP | if self.icon.is_null() { 0 } else { NIF_ICON };
        data.hIcon = self.icon;
        fill(&mut data.szTip, &self.shared.content().tooltip);
        let added = window::tell(NIM_ADD, &data);
        if added {
            data.Anonymous = NOTIFYICONDATAW_0 { uVersion: NOTIFYICON_VERSION_4 };
            window::tell(NIM_SETVERSION, &data);
        }
        self.shared.visible.store(added, Ordering::Relaxed);
    }

    /// What the person did with the icon. Since version 4 the event is the low word of lParam, the place wParam.
    fn event(&self, window: HWND, wparam: usize, lparam: LPARAM) {
        let (x, y) = (i32::from(wparam as u16 as i16), i32::from((wparam >> 16) as u16 as i16));
        match lparam as u32 & 0xffff {
            NIN_SELECT | KEY_SELECT if self.look.clicks() => (self.report)(Event::Click),
            NIN_SELECT | KEY_SELECT | WM_CONTEXTMENU => {
                if let Some(id) = self.choose(window, x, y) {
                    (self.report)(Event::Entry(id));
                }
            }
            _ => {}
        }
    }

    /// Opens the menu at a place of the screen and waits for what is chosen, if something is.
    fn choose(&self, window: HWND, x: i32, y: i32) -> Option<u32> {
        if self.open.replace(true) {
            return None;
        }
        // The numbers of the entries by their place: the menu's own numbers count from 1.
        let mut ids = Vec::new();
        let menu = Menu::new(&self.shared.content().entries, &mut ids);
        // SAFETY: `menu` lives through the calls, `window` is this thread's. A window in front is what makes the menu close
        // when the person clicks elsewhere; the empty message afterwards is what the documentation of TrackPopupMenu asks for
        // so that it opens again. With TPM_RETURNCMD the result is the number of the entry, or 0.
        let chosen = unsafe {
            SetForegroundWindow(window);
            let flags = TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON;
            let chosen = TrackPopupMenu(menu.0, flags, x, y, 0, window, std::ptr::null());
            PostMessageW(window, WM_NULL, 0, 0);
            chosen
        };
        self.open.set(false);
        usize::try_from(chosen).ok()?.checked_sub(1).and_then(|at| ids.get(at)).copied()
    }
}

/// A popup menu, destroyed with its submenus when dropped.
struct Menu(HMENU);

impl Menu {
    fn new(entries: &[Entry], ids: &mut Vec<u32>) -> Menu {
        // SAFETY: no conditions; a null handle makes the calls below fail, nothing else.
        let menu = Menu(unsafe { CreatePopupMenu() });
        for Entry { id, label, kind } in entries {
            let grey = |enabled: &bool| if *enabled { 0 } else { MF_GRAYED };
            let (flags, number, label) = match kind {
                Kind::Separator => (MF_SEPARATOR, 0, wide("")),
                Kind::Entry { enabled, checked } => {
                    ids.push(*id);
                    let check = if *checked == Some(true) { MF_CHECKED } else { 0 };
                    (MF_STRING | grey(enabled) | check, ids.len(), text(label))
                }
                Kind::Submenu { enabled, entries } => {
                    let submenu = Menu::new(entries, ids);
                    let flags = MF_POPUP | grey(enabled);
                    // From here on it goes with the menu it is in.
                    let handle = std::mem::ManuallyDrop::new(submenu).0;
                    (flags, handle as usize, text(label))
                }
            };
            // SAFETY: `label` is a zero-ended string that lives through the call, which copies it; the number is that of an
            // entry or, with MF_POPUP, the handle of a menu that is in no other.
            unsafe { AppendMenuW(menu.0, flags, number, label.as_ptr()) };
        }
        menu
    }
}

impl Drop for Menu {
    fn drop(&mut self) {
        // SAFETY: made by `new`, in no other menu and open no longer.
        unsafe { DestroyMenu(self.0) };
    }
}

/// A label: `&` marks the key of an entry, two are one; a tab would begin the column of shortcuts.
fn text(label: &str) -> Vec<u16> {
    wide(&label.replace('&', "&&").replace('\t', " "))
}

/// The image nearest to the size of small icons, as an icon of Windows; null without one.
fn picture(images: &[Icon]) -> HICON {
    // SAFETY: reads a setting of the system.
    let wanted = u32::try_from(unsafe { GetSystemMetrics(SM_CXSMICON) }).unwrap_or(16);
    let Some(image) = nearest(images, wanted) else { return std::ptr::null_mut() };
    let bgra: Vec<u8> = image.rgba.as_chunks().0.iter().flat_map(|[r, g, b, a]| [*b, *g, *r, *a]).collect();
    // One bit a pixel, lines of whole words; all zero: the alpha says what shows.
    let mask = vec![0u8; (image.width.div_ceil(16) * 2 * image.height) as usize];
    // SAFETY: both images have the bytes their size asks for – 32 bits a pixel (`Icon::whole`, checked in `start`), and the
    // mask as made above – and live through the call, which copies them.
    unsafe {
        CreateIcon(std::ptr::null_mut(), image.width as i32, image.height as i32, 1, 32, mask.as_ptr(), bgra.as_ptr())
    }
}

/// The smallest image that has the size, or the largest.
fn nearest(images: &[Icon], wanted: u32) -> Option<&Icon> {
    let large = images.iter().filter(|image| image.width >= wanted).min_by_key(|image| image.width);
    large.or_else(|| images.iter().max_by_key(|image| image.width))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_nearest_image() {
        let image = |width| Icon { width, height: 1, rgba: vec![0; width as usize * 4] };
        let images = [image(16), image(64), image(32)];
        let width = |wanted| nearest(&images, wanted).map(|image| image.width);
        assert_eq!((width(16), width(20), width(33), width(100)), (Some(16), Some(32), Some(64), Some(64)));
        assert!(nearest(&[], 16).is_none());
    }

    #[test]
    fn labels() {
        assert_eq!(text("a & b\tc"), wide("a && b c"));
    }
}
