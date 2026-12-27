// SPDX-License-Identifier: MIT
// The app's window for lib/app/window.dart: hidden instead of closed while the app has an icon in the menu bar, and shown
// again.

import AppKit
import FlutterMacOS

final class AppWindow: NSObject, NSWindowDelegate {
    private weak var view: NSView?
    /// The window's delegate before, which goes on hearing everything but that the window closes.
    private weak var before: NSWindowDelegate?

    init(view: NSView) {
        self.view = view
    }

    func handle(_ call: FlutterMethodCall, result: @escaping FlutterResult) {
        guard let window = view?.window else { return result(nil) }
        switch call.method {
        case "front":
            if window.isMiniaturized { window.deminiaturize(nil) }
            window.makeKeyAndOrderFront(nil)
            NSApp.activate(ignoringOtherApps: true)
        case "hideOnClose":
            hideOnClose(call.arguments as? Bool ?? false, window)
        default:
            return result(FlutterMethodNotImplemented)
        }
        result(nil)
    }

    private func hideOnClose(_ on: Bool, _ window: NSWindow) {
        if on, window.delegate !== self {
            before = window.delegate
            window.delegate = self
        } else if !on, window.delegate === self {
            window.delegate = before
            before = nil
        }
    }

    func windowShouldClose(_ sender: NSWindow) -> Bool {
        // The app, as ⌘H does it: taking the window alone off the screen, the last one, ends an app that is to end after
        // its last window (`applicationShouldTerminateAfterLastWindowClosed`).
        NSApp.hide(nil)
        return false
    }

    override func responds(to selector: Selector!) -> Bool {
        super.responds(to: selector) || before?.responds(to: selector) == true
    }

    override func forwardingTarget(for selector: Selector!) -> Any? {
        before?.responds(to: selector) == true ? before : super.forwardingTarget(for: selector)
    }
}
