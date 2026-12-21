import AppKit
import Darwin
import MetronKit

/// Quit, Force Quit, Pause and Background Mode: everything in Metron that
/// changes another process. It happens only in the app, only for the user's
/// own processes, and only when they choose it. Quitting asks first; the
/// others don't, because the same menu item undoes them. The Rust side has
/// nothing like it. Nice values and core affinity are never touched.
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
        /// Its executable, if known.
        var path: String?
    }

    struct Helper: Equatable {
        var pid: Int32
        var startTimeMs: UInt64
    }

    enum Refusal: Error, Equatable {
        case metron, notYours, gone, noMainProcess, partOfMacOS
        case failed(String)

        var reason: String {
            switch self {
            case .metron: "This is Metron itself. Quit it from its own menu."
            case .notYours: "It belongs to root or another user."
            case .gone: "It has already ended."
            case .noMainProcess: "It has no main process. Open the row and choose one of its processes."
            case .partOfMacOS: "It is part of macOS. Pausing it could freeze your Mac."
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
            isApp: NSRunningApplication(processIdentifier: row.pid) != nil, path: row.path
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

    /// Why "“Orbit” can’t be `what`".
    static func explain(_ refusal: Refusal, name: String, what: String = "quit") {
        let alert = NSAlert()
        alert.messageText = "“\(name)” can’t be \(what)"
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
        // While it is paused it can't react to being asked.
        if !force, state(target.pid)?.isPaused == true { try resume(target) }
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

    // MARK: Pause

    static let pauseHelp = "It stands still until you resume it. Programs started from it go on. "
        + "Its network connections may break, and others may wait for it."

    /// Stops it and its helpers until `resume`. Memory and windows stay.
    static func pause(_ target: Target) throws(Refusal) {
        guard !isPartOfMacOS(target.path) else { throw .partOfMacOS }
        try check(target.pid, startTimeMs: target.startTimeMs)
        try send(SIGSTOP, to: target.pid)
        helpers(of: target).forEach { try? send(SIGSTOP, to: $0) }
    }

    /// Also for what something else stopped, such as ⌃Z in a terminal.
    static func resume(_ target: Target) throws(Refusal) {
        try check(target.pid, startTimeMs: target.startTimeMs)
        for pid in helpers(of: target) + [target.pid] where state(pid)?.isPaused == true {
            try send(SIGCONT, to: pid)
        }
    }

    /// Whether macOS itself needs it. Apps that come with macOS, such as
    /// Safari, aren't meant; neither are tools such as `/usr/bin/make`.
    static func isPartOfMacOS(_ path: String?) -> Bool {
        guard let path else { return true } // better not to try
        return path.hasPrefix("/System/") && !path.contains("/Applications/")
            || ["/Library/Apple/", "/usr/libexec/", "/usr/sbin/", "/sbin/"].contains(where: path.hasPrefix)
    }

    /// Those that are still what the user saw.
    private static func helpers(of target: Target) -> [Int32] {
        target.helpers.filter { (try? check($0.pid, startTimeMs: $0.startTimeMs)) != nil }.map(\.pid)
    }

    // MARK: Background Mode

    static func backgroundHelp(topTier: String?) -> String {
        "macOS keeps it off the \(topTier ?? "fastest") cores and slows its disk and network use, "
            + "also for what it started. It stays that way until you turn it off or it ends."
    }
    static let ownBackgroundHelp = "It put itself in the background, and only it can change that."

    /// Turns it on or off for the process, its helpers and everything they
    /// started. New processes take it over from the one that starts them, so
    /// turning it off for one alone would leave the others behind.
    static func setBackground(_ on: Bool, for target: Target) throws(Refusal) {
        func set(_ pid: Int32) throws(Refusal) {
            guard setpriority(PRIO_DARWIN_PROCESS, id_t(pid), on ? PRIO_DARWIN_BG : 0) == 0 else {
                throw errno == ESRCH ? .gone : .failed(String(cString: strerror(errno)))
            }
        }
        try check(target.pid, startTimeMs: target.startTimeMs)
        try set(target.pid)
        var open = helpers(of: target)
        open.forEach { try? set($0) }
        open.append(target.pid)
        // Never Metron, which may have been started from a terminal, nor
        // anything below it.
        var seen = Set(open + [getpid()])
        while let parent = open.popLast() {
            for child in children(of: parent) where seen.insert(child).inserted {
                guard (try? identity(child))?.uid == getuid(), (try? set(child)) != nil else { continue }
                open.append(child)
            }
        }
    }

    private static func children(of pid: Int32) -> [Int32] {
        let size = Int32(MemoryLayout<Int32>.size)
        // Room for some that start meanwhile.
        let wanted = proc_listpids(UInt32(PROC_PPID_ONLY), UInt32(pid), nil, 0) / size + 16
        guard wanted > 16 else { return [] }
        var pids = [Int32](repeating: 0, count: Int(wanted))
        let bytes = proc_listpids(UInt32(PROC_PPID_ONLY), UInt32(pid), &pids, wanted * size)
        return pids.prefix(Int(max(bytes, 0) / size)).filter { $0 > 1 }
    }

    // MARK: State

    struct State: Equatable {
        enum Background { case off, on, chosen }
        var isPaused = false
        /// `chosen`: by the process itself.
        var background = Background.off
    }

    /// As it is right now; nil when it has ended or isn't the user's.
    static func state(_ pid: Int32) -> State? { (try? identity(pid))?.state }

    /// What the menus offer for a process.
    struct Offer: Equatable {
        var state = State()
        /// Why it can't be quit or put in the background.
        var refusal: Refusal?
        var pauseRefusal: Refusal?
    }

    static func offer(_ target: Result<Target, Refusal>) -> Offer {
        do throws(Refusal) {
            let target = try target.get()
            try check(target.pid, startTimeMs: target.startTimeMs)
            let state = state(target.pid) ?? State()
            // Whatever is paused can be resumed.
            return Offer(
                state: state, pauseRefusal: !state.isPaused && isPartOfMacOS(target.path) ? .partOfMacOS : nil
            )
        } catch {
            return Offer(refusal: error, pauseRefusal: error)
        }
    }

    // MARK: Checks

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
    private static func identity(_ pid: Int32) throws(Refusal) -> (uid: uid_t, startTimeMs: UInt64, state: State) {
        var info = proc_bsdinfo()
        let size = Int32(MemoryLayout<proc_bsdinfo>.size)
        guard proc_pidinfo(pid, PROC_PIDTBSDINFO, 0, &info, size) == size else {
            throw errno == EPERM ? .notYours : .gone
        }
        // PROC_FLAG_EXT_DARWINBG and PROC_FLAG_DARWINBG: only Apple's
        // open-source headers have them.
        let background: State.Background =
            info.pbi_flags & 0x1_0000 != 0 ? .on : info.pbi_flags & 0x8000 != 0 ? .chosen : .off
        return (
            info.pbi_uid,
            // Rounded like `ProcessRow.startTimeMs`.
            (info.pbi_start_tvsec * 1_000_000 + info.pbi_start_tvusec) / 1000,
            State(isPaused: info.pbi_status == UInt32(SSTOP), background: background)
        )
    }
}
