// SPDX-License-Identifier: MIT
//! A hidden window: what the notification area sends its messages to.

use windows_sys::Win32::Foundation::{ERROR_CLASS_ALREADY_EXISTS, GetLastError, HWND, LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Shell::{NOTIFYICONDATAW, Shell_NotifyIconW};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GWLP_USERDATA, GetMessageW, GetWindowLongPtrW,
    MSG, PostQuitMessage, RegisterClassW, SetWindowLongPtrW, TranslateMessage, WM_APP, WM_DESTROY, WNDCLASSW,
    WS_OVERLAPPED,
};

use super::wide;

/// The message the notification area sends for an icon.
pub const FROM_ICON: u32 = WM_APP + 1;

/// Handles a message of the window, or leaves it to the system (`false`).
type Handler = dyn Fn(HWND, u32, WPARAM, LPARAM) -> bool;

/// Opens a hidden window, tells `opened` of it and handles its messages with `handler` until it is destroyed.
/// A top-level window, not a message-only one: only those hear that the taskbar was made anew.
pub fn run(handler: Box<Handler>, opened: impl FnOnce(HWND)) -> Result<(), String> {
    let class = wide(concat!("kernoid-desktop ", env!("CARGO_PKG_VERSION")));
    // SAFETY: asks for the handle of the program's own module, which is never unloaded.
    let module = unsafe { GetModuleHandleW(std::ptr::null()) };
    let description = WNDCLASSW {
        style: 0,
        lpfnWndProc: Some(procedure),
        cbClsExtra: 0,
        cbWndExtra: 0,
        hInstance: module,
        hIcon: std::ptr::null_mut(),
        hCursor: std::ptr::null_mut(),
        hbrBackground: std::ptr::null_mut(),
        lpszMenuName: std::ptr::null(),
        lpszClassName: class.as_ptr(),
    };
    // SAFETY: `description` and the name in it live through the call; `procedure` has the signature of a window
    // procedure. GetLastError reads the calling thread's last error.
    if unsafe { RegisterClassW(&description) } == 0 && unsafe { GetLastError() } != ERROR_CLASS_ALREADY_EXISTS {
        return Err(last_error("RegisterClassW"));
    }
    // SAFETY: `class` is a zero-ended string that lives through the call and names a class registered above; no parent,
    // menu or parameter.
    let window = unsafe {
        CreateWindowExW(
            0,
            class.as_ptr(),
            std::ptr::null(),
            WS_OVERLAPPED,
            0,
            0,
            0,
            0,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            module,
            std::ptr::null(),
        )
    };
    if window.is_null() {
        return Err(last_error("CreateWindowExW"));
    }
    // SAFETY: the window is this thread's. `handler` lives until the end of this function, which comes after the window's
    // messages have ended: `procedure`, which reads the pointer, is called no more.
    unsafe { SetWindowLongPtrW(window, GWLP_USERDATA, (&raw const handler) as isize) };
    opened(window);
    // SAFETY: an all-zero MSG is valid.
    let mut message: MSG = unsafe { std::mem::zeroed() };
    // SAFETY: `message` is this function's own; the calls handle the messages of this thread's windows. GetMessageW returns
    // 0 for WM_QUIT, which the window posts when it is destroyed, and -1 for an error.
    unsafe {
        while GetMessageW(&mut message, std::ptr::null_mut(), 0, 0) > 0 {
            TranslateMessage(&message);
            DispatchMessageW(&message);
        }
        // Nothing to do if it is gone already, as it should be.
        SetWindowLongPtrW(window, GWLP_USERDATA, 0);
    }
    drop(handler);
    Ok(())
}

/// Destroys a window of this thread, which ends its [`run`].
pub fn destroy(window: HWND) {
    // SAFETY: a handle that is not (or no longer) a window of this thread makes the call fail, nothing else.
    unsafe { DestroyWindow(window) };
}

/// The window procedure of the class.
unsafe extern "system" fn procedure(window: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    // SAFETY: the system calls this with a window of the class.
    let handler = unsafe { GetWindowLongPtrW(window, GWLP_USERDATA) } as *const Box<Handler>;
    // SAFETY: null before `run` has set it; from then on it points to `run`'s handler, which outlives the window. It is
    // only ever shared, also when a menu's own loop calls this again within the handler.
    let handled = unsafe { handler.as_ref() }.is_some_and(|handler| handler(window, message, wparam, lparam));
    if message == WM_DESTROY {
        // SAFETY: ends the message loop of this thread.
        unsafe { PostQuitMessage(0) };
    }
    if handled {
        return 0;
    }
    // SAFETY: what the system called this with, passed on.
    unsafe { DefWindowProcW(window, message, wparam, lparam) }
}

/// An icon of `window` as the notification area takes it, without anything set.
pub fn icon_data(window: HWND) -> NOTIFYICONDATAW {
    NOTIFYICONDATAW {
        cbSize: size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: window,
        uID: 1,
        uCallbackMessage: FROM_ICON,
        ..Default::default()
    }
}

/// Tells the notification area about an icon (`NIM_…`); false when it did not take it.
pub fn tell(message: u32, data: &NOTIFYICONDATAW) -> bool {
    // SAFETY: `data` is a whole NOTIFYICONDATAW with its size in it, read during the call.
    unsafe { Shell_NotifyIconW(message, data) != 0 }
}

pub fn last_error(call: &str) -> String {
    // SAFETY: reads the calling thread's last error, nothing else.
    format!("{call}: error {}", unsafe { GetLastError() })
}
