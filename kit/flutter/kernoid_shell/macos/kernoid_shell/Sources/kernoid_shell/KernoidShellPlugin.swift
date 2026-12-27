// SPDX-License-Identifier: MIT
// Files dragged onto the app's window, for `KFileDrop` (lib/widgets/drop.dart): AppKit tells them to a view alone.
// And the window hidden when it is closed (AppWindow.swift).

import AppKit
import FlutterMacOS

public class KernoidShellPlugin: NSObject, FlutterPlugin {
    public static func register(with registrar: FlutterPluginRegistrar) {
        guard let view = registrar.viewController?.view else { return }
        let channel = FlutterMethodChannel(
            name: "dev.kernoid.kernoid_shell/drop", binaryMessenger: registrar.messenger)
        DroppedFiles.clear()
        view.addSubview(DropView(frame: view.bounds, channel: channel))
        let window = FlutterMethodChannel(
            name: "dev.kernoid.kernoid_shell/window", binaryMessenger: registrar.messenger)
        let appWindow = AppWindow(view: view)
        window.setMethodCallHandler(appWindow.handle)
    }
}

/// Lies over Flutter's view and shows nothing; the mouse goes on to the view under it, its next responder.
private final class DropView: NSView {
    private let channel: FlutterMethodChannel
    /// Where programs write the files they only promised, off the main thread.
    private let writers = OperationQueue()

    init(frame: NSRect, channel: FlutterMethodChannel) {
        self.channel = channel
        super.init(frame: frame)
        autoresizingMask = [.width, .height]
        let promised = NSFilePromiseReceiver.readableDraggedTypes.map { NSPasteboard.PasteboardType($0) }
        registerForDraggedTypes([.fileURL] + promised)
    }

    required init?(coder: NSCoder) {
        nil
    }

    override func draggingEntered(_ sender: NSDraggingInfo) -> NSDragOperation {
        draggingUpdated(sender)
    }

    override func draggingUpdated(_ sender: NSDraggingInfo) -> NSDragOperation {
        channel.invokeMethod("over", arguments: place(sender))
        return .copy
    }

    override func draggingExited(_ sender: NSDraggingInfo?) {
        channel.invokeMethod("left", arguments: nil)
    }

    override func performDragOperation(_ sender: NSDraggingInfo) -> Bool {
        let place = place(sender)
        let board = sender.draggingPasteboard
        let urls = board.readObjects(forClasses: [NSURL.self], options: [.urlReadingFileURLsOnly: true]) as? [URL] ?? []
        if !urls.isEmpty {
            dropped(urls, at: place)
            return true
        }
        let promises = board.readObjects(forClasses: [NSFilePromiseReceiver.self]) as? [NSFilePromiseReceiver] ?? []
        guard !promises.isEmpty, let folder = DroppedFiles.folder() else {
            draggingExited(sender)
            return false
        }
        let all = DispatchGroup()
        var written: [URL] = []
        for promise in promises {
            // Told once for each of its files.
            let files = max(promise.fileTypes.count, 1)
            for _ in 0..<files { all.enter() }
            var left = files
            promise.receivePromisedFiles(atDestination: folder, options: [:], operationQueue: writers) { url, error in
                DispatchQueue.main.async {
                    guard left > 0 else { return }
                    left -= 1
                    if error == nil { written.append(url) }
                    all.leave()
                }
            }
        }
        // The app answers once it has done with the files, or did not take them.
        all.notify(queue: .main) {
            self.dropped(written, at: place) { _ in DroppedFiles.remove(folder) }
        }
        return true
    }

    private func dropped(_ urls: [URL], at place: [String: Any], done: FlutterResult? = nil) {
        channel.invokeMethod("dropped", arguments: place.merging(["paths": urls.map(\.path)]) { $1 }, result: done)
    }

    /// In pixels, from the top left, as Flutter counts.
    private func place(_ sender: NSDraggingInfo) -> [String: Any] {
        let point = convert(sender.draggingLocation, from: nil)
        let scale = window?.backingScaleFactor ?? 1
        return ["x": point.x * scale, "y": (bounds.height - point.y) * scale]
    }
}
