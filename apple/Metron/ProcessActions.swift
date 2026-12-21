import AppKit
import Darwin
import MetronKit

/// Quit and Force Quit: the only thing in Metron that changes another
/// process. It happens only in the app, only for the user's own processes,
/// and only after they confirmed it. The Rust side has nothing like it.
@MainActor enum ProcessActions {
    /// Who to end, as seen when the user asked.
    struct Target: Equatable {
        var pid: Int32
        /// With the pid it says which process this is: pids are used again.
        var startTimeMs: UInt64
        var name: String
        /// An app can still ask to save; anything else just ends.
        var isApp: Bool
        /// The app's other processes that run from inside its bundle, such as
        /// a crash reporter. They don't always end with it, so Force Quit
        /// ends them too.
        var helpers: [Helper] = []
        /// What else belongs to the app, such as programs started from it.
        var others = 0
    }

    struct Helper: Equatable {
        var pid: Int32
        var startTimeMs: UInt64
    }

    enum Refusal: Error, Equatable {
        case metron, notYours, gone, noMainProcess
        case failed(String)

        var reason: String {
            switch self {
            case .metron: "This is Metron itself. Quit it from its own menu."
            case .notYours: "It belongs to root or another user."
            case .gone: "It has already ended."
            case .noMainProcess: "It has no main process. Open the row and choose one of its processes."
            case .failed(let why): why
            }
        }
    }

    // MARK: Who

    /// The process behind a row of the grid, or why it can't be quit. An
    /// app's main process, or its row, stands for the whole app.
    static func target(
        _ pid: Int32, in arrangement: ProcessArrangement,
        isMain: (Int32, _ bundle: String) -> Bool = {
            NSRunningApplication(processIdentifier: $0)?.bundleURL?.path == $1
        }
    ) -> Result<Target, Refusal> {
        guard let row = arrangement.rows[pid], !arrangement.exited.contains(pid) else { return .failure(.gone) }
        let isGroup = arrangement.groups[pid] != nil
        guard let bundle = isGroup ? row.path : row.path.flatMap(outermostBundle) else {
            return isGroup ? .failure(.noMainProcess) : target(row)
        }
        if !isGroup, row.appId == nil || !isMain(pid, bundle) { return target(row) }

        let members = arrangement.rows.values
            .filter { $0.pid > 0 && $0.appId == row.appId && !arrangement.exited.contains($0.pid) }
            .sorted { $0.pid < $1.pid }
        let main = members.first { isMain($0.pid, bundle) }
        var helpers = members
            .filter { $0.pid != main?.pid && $0.path?.hasPrefix(bundle + "/") == true }
            .compactMap { try? target($0).get() }
        var result: Target
        if let main {
            switch target(main) {
            case .success(let target): result = target
            case .failure(let refusal): return .failure(refusal)
            }
        } else {
            // The app has quit and left these behind.
            guard !helpers.isEmpty else { return .failure(.noMainProcess) }
            result = helpers.removeFirst()
            (result.name, result.isApp) = (row.name, false)
        }
        result.helpers = helpers.map { Helper(pid: $0.pid, startTimeMs: $0.startTimeMs) }
        result.others = members.count - 1 - helpers.count
        return .success(result)
    }

    /// `/Applications/A.app` for anything inside it, also inside a helper's
    /// own bundle.
    private static func outermostBundle(_ path: String) -> String? {
        path.range(of: ".app/").map { String(path[..<$0.lowerBound]) + ".app" }
    }

    static func target(_ row: ProcessRow) -> Result<Target, Refusal> {
        // 0 and negative pids mean whole groups to `kill`, and 1 is launchd.
        guard row.pid > 1, let start = row.startTimeMs, row.uid == getuid() else { return .failure(.notYours) }
        if row.pid == getpid() { return .failure(.metron) }
        return .success(Target(
            pid: row.pid, startTimeMs: start, name: row.name,
            isApp: NSRunningApplication(processIdentifier: row.pid) != nil
        ))
    }

    // MARK: Ask

    /// The question before anything happens.
    static func confirmation(_ target: Target, force: Bool) -> NSAlert {
        let alert = NSAlert()
        alert.alertStyle = .warning
        alert.messageText = force ? "Force “\(target.name)” to quit?" : "Quit “\(target.name)”?"
        var text = ["PID \(target.pid)."]
        if target.name == "loginwindow" {
            text.append("This logs you out, and every open app is closed.")
        } else if force {
            text.append("It ends at once, and unsaved changes are lost.")
        } else if target.isApp {
            text.append("It may ask you to save your changes first.")
        } else {
            text.append("It is asked to end, and may lose what it hasn’t saved.")
        }
        // Quit leaves them to the app, which may still ask to save.
        let ended = force || !target.isApp ? target.helpers.count : 0
        if ended > 0 {
            text.append(
                ended == 1 ? "Its other process is ended too." : "Its \(ended) other processes are ended too."
            )
        }
        let others = target.others + target.helpers.count - ended
        if others > 0, ended > 0 {
            text.append(
                others == 1
                    ? "One more was started from it and may end with it."
                    : "\(others) more were started from it and may end with it."
            )
        } else if others > 0 {
            text.append(
                others == 1
                    ? "One other process belongs to it and normally ends with it."
                    : "\(others) other processes belong to it and normally end with it."
            )
        }
        alert.informativeText = text.joined(separator: " ")
        let quit = alert.addButton(withTitle: force ? "Force Quit" : "Quit")
        quit.hasDestructiveAction = force
        let cancel = alert.addButton(withTitle: "Cancel")
        if force {
            // Return must not end something for good.
            quit.keyEquivalent = ""
            cancel.keyEquivalent = "\r"
        }
        return alert
    }

    /// Asks, then quits. `done` gets the outcome, unless the user cancelled.
    static func ask(_ target: Target, force: Bool, done: @escaping @MainActor (Result<Void, Refusal>) -> Void) {
        show(confirmation(target, force: force)) { answer in
            guard answer == .alertFirstButtonReturn else { return }
            done(Result { () throws(Refusal) in try quit(target, force: force) })
        }
    }

    static func explain(_ refusal: Refusal, name: String) {
        let alert = NSAlert()
        alert.messageText = "“\(name)” can’t be quit"
        alert.informativeText = refusal.reason
        show(alert) { _ in }
    }

    private static func show(_ alert: NSAlert, then: @escaping @MainActor (NSApplication.ModalResponse) -> Void) {
        if let window = NSApp.keyWindow ?? NSApp.mainWindow {
            alert.beginSheetModal(for: window) { answer in MainActor.assumeIsolated { then(answer) } }
        } else {
            then(alert.runModal())
        }
    }

    // MARK: Do

    /// Ends it, if it is still the process the user saw.
    static func quit(_ target: Target, force: Bool) throws(Refusal) {
        try check(target.pid, startTimeMs: target.startTimeMs)
        // An app gets the chance to save. If it can't be asked that way, the
        // signal below does the same as for any other process.
        if !force, let app = NSRunningApplication(processIdentifier: target.pid), app.terminate() { return }
        try send(force ? SIGKILL : SIGTERM, to: target.pid)
        guard force || !target.isApp else { return }
        for helper in target.helpers {
            do {
                try check(helper.pid, startTimeMs: helper.startTimeMs)
                try send(force ? SIGKILL : SIGTERM, to: helper.pid)
            } catch .gone {
                // Most end by themselves as soon as the app is gone.
            }
        }
    }

    /// Throws unless the pid is one the user may end, and still belongs to
    /// the process they saw.
    private static func check(_ pid: Int32, startTimeMs: UInt64) throws(Refusal) {
        guard pid > 1 else { throw .notYours }
        guard pid != getpid() else { throw .metron }
        let now = try identity(pid)
        guard now.uid == getuid() else { throw .notYours }
        guard now.startTimeMs == startTimeMs else { throw .gone }
    }

    private static func send(_ signal: Int32, to pid: Int32) throws(Refusal) {
        guard kill(pid, signal) == 0 else {
            throw errno == ESRCH ? .gone : .failed(String(cString: strerror(errno)))
        }
    }

    /// Who has this pid right now.
    private static func identity(_ pid: Int32) throws(Refusal) -> (uid: uid_t, startTimeMs: UInt64) {
        var info = proc_bsdinfo()
        let size = Int32(MemoryLayout<proc_bsdinfo>.size)
        guard proc_pidinfo(pid, PROC_PIDTBSDINFO, 0, &info, size) == size else {
            throw errno == EPERM ? .notYours : .gone
        }
        // Rounded like `ProcessRow.startTimeMs`.
        return (info.pbi_uid, (info.pbi_start_tvsec * 1_000_000 + info.pbi_start_tvusec) / 1000)
    }
}
