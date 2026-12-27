// SPDX-License-Identifier: MIT
// Files dragged onto the app's window, for `KFileDrop` (lib/widgets/drop.dart): AppKit tells them to a view alone.

import AppKit
import FlutterMacOS

public class KernoidShellPlugin: NSObject, FlutterPlugin {
    public static func register(with registrar: FlutterPluginRegistrar) {
        guard let view = registrar.viewController?.view else { return }
        let channel = FlutterMethodChannel(
            name: "dev.kernoid.kernoid_shell/drop", binaryMessenger: registrar.messenger)
        view.addSubview(DropView(frame: view.bounds, channel: channel))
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
        // A folder for each drop: two may promise files of the same name.
        let folder = FileManager.default.temporaryDirectory
            .appendingPathComponent("dropped", isDirectory: true)
            .appendingPathComponent(UUID().uuidString, isDirectory: true)
        guard !promises.isEmpty,
            (try? FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)) != nil
        else {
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
        all.notify(queue: .main) { self.dropped(written, at: place) }
        return true
    }

    private func dropped(_ urls: [URL], at place: [String: Any]) {
        channel.invokeMethod("dropped", arguments: place.merging(["paths": urls.map(\.path)]) { $1 })
    }

    /// In pixels, from the top left, as Flutter counts.
    private func place(_ sender: NSDraggingInfo) -> [String: Any] {
        let point = convert(sender.draggingLocation, from: nil)
        let scale = window?.backingScaleFactor ?? 1
        return ["x": point.x * scale, "y": (bounds.height - point.y) * scale]
    }
}
