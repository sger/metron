import Foundation

/// A process's open files as the inspector lists them.
extension OpenFiles {
    /// Those with every word of `search` in their path.
    public func matching(_ search: String) -> [OpenFile] {
        let words = search.split(separator: " ")
        return files.filter { file in words.allSatisfy { file.path.localizedCaseInsensitiveContains($0) } }
    }

    /// "37 files · 4 folders · 12 sockets", without what there is none of.
    public var summary: String {
        func count(_ n: Int, _ one: String, _ many: String) -> String? {
            n == 0 ? nil : "\(n) \(n == 1 ? one : many)"
        }
        let folders = files.count { $0.kind == .folder || $0.kind == .workingFolder }
        let devices = files.count { $0.kind == .device }
        let parts = [
            count(files.count - folders - devices, "file", "files"),
            count(folders, "folder", "folders"),
            count(devices, "device", "devices"),
            count(Int(sockets), "socket", "sockets"),
            count(Int(pipes), "pipe", "pipes"),
            count(Int(others), "other", "others"),
        ].compactMap(\.self)
        return parts.isEmpty ? "Nothing is open" : parts.joined(separator: " · ")
    }
}

extension OpenFile: Identifiable {
    /// Every path is there once.
    public var id: String { path }

    public var name: String { path == "/" ? path : (path as NSString).lastPathComponent }
    public var folder: String { (path as NSString).deletingLastPathComponent }

    /// What stands beside the name, if anything.
    public var note: String? {
        if deleted { return "deleted" }
        if kind == .workingFolder { return "working folder" }
        return writable ? "writes" : nil
    }
}
