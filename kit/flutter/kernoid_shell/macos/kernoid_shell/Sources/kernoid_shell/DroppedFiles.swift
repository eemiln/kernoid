// SPDX-License-Identifier: MIT
// Where files lie that another program only promised and wrote when they were dropped: in a folder of this app among
// the temporary ones, removed once the app has done with them – and at its next start, if it ended before.

import AppKit

enum DroppedFiles {
    /// This app's alone: without a sandbox all the programs of a person share the temporary folder.
    static var root: URL {
        let app = Bundle.main.bundleIdentifier ?? ProcessInfo.processInfo.processName
        return FileManager.default.temporaryDirectory
            .appendingPathComponent("\(app).kernoid_shell.dropped", isDirectory: true)
    }

    /// A new folder for one drop: two may promise files of the same name.
    static func folder() -> URL? {
        let name = "\(ProcessInfo.processInfo.processIdentifier)-\(UUID().uuidString)"
        let folder = root.appendingPathComponent(name, isDirectory: true)
        let made: ()? = try? FileManager.default.createDirectory(
            at: folder, withIntermediateDirectories: true, attributes: [.posixPermissions: 0o700])
        return made == nil ? nil : folder
    }

    /// Off the main thread: there may be much in it.
    static func remove(_ folder: URL) {
        DispatchQueue.global(qos: .utility).async { try? FileManager.default.removeItem(at: folder) }
    }

    /// Removes what earlier runs of the app left; what another run of it that still goes on uses stays.
    static func clear() {
        let app = Bundle.main.bundleIdentifier ?? ""
        var running = Set(NSRunningApplication.runningApplications(withBundleIdentifier: app).map(\.processIdentifier))
        running.insert(ProcessInfo.processInfo.processIdentifier)
        let left = (try? FileManager.default.contentsOfDirectory(at: root, includingPropertiesForKeys: nil)) ?? []
        for folder in left {
            let process = folder.lastPathComponent.split(separator: "-").first.flatMap { pid_t($0) }
            if let process = process, running.contains(process) { continue }
            remove(folder)
        }
    }
}
