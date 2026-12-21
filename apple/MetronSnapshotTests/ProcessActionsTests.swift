import AppKit
import Foundation
import MetronKit
import Testing

/// Quitting, pausing and Background Mode, against processes these tests start
/// themselves.
@Suite(.serialized) @MainActor struct ProcessActionsTests {
    /// Something that would run for a minute, and what Metron knows of it.
    private func sleeper(_ arguments: [String] = ["-c", "exec sleep 60"]) throws -> (Process, ProcessActions.Target) {
        let process = Process()
        process.executableURL = URL(filePath: "/bin/sh")
        process.arguments = arguments
        try process.run()
        var info = proc_bsdinfo()
        let size = Int32(MemoryLayout<proc_bsdinfo>.size)
        try #require(proc_pidinfo(process.processIdentifier, PROC_PIDTBSDINFO, 0, &info, size) == size)
        let start = info.pbi_start_tvsec * 1000 + info.pbi_start_tvusec / 1000
        let row = Self.row(process.processIdentifier, startTimeMs: start)
        return (process, try ProcessActions.target(row).get())
    }

    private static func row(_ pid: Int32, startTimeMs: UInt64?, uid: UInt32 = getuid()) -> ProcessRow {
        var row = Fixture.snapshot().processes.first { $0.name == "Quill" }!
        (row.pid, row.name, row.startTimeMs, row.uid, row.appId) = (pid, "sh", startTimeMs, uid, nil)
        return row
    }

    private func refusal(_ row: ProcessRow) -> ProcessActions.Refusal? {
        if case .failure(let refusal) = ProcessActions.target(row) { refusal } else { nil }
    }

    @Test func quitAsksWithATerminateSignal() throws {
        let (process, target) = try sleeper()
        #expect(!target.isApp)
        try ProcessActions.quit(target, force: false)
        process.waitUntilExit()
        #expect(process.terminationReason == .uncaughtSignal && process.terminationStatus == SIGTERM)
        // The pid is free now, and may be somebody else's any moment.
        #expect(throws: ProcessActions.Refusal.gone) { try ProcessActions.quit(target, force: true) }
    }

    @Test func forceQuitDoesNotAsk() throws {
        let (process, target) = try sleeper(["-c", "trap '' TERM; exec sleep 60"])
        try ProcessActions.quit(target, force: true)
        process.waitUntilExit()
        #expect(process.terminationReason == .uncaughtSignal && process.terminationStatus == SIGKILL)
    }

    /// The pid is in use again, by a process the user never saw.
    @Test func anotherProcessWithThatPidIsSpared() throws {
        var (process, target) = try sleeper()
        defer { process.terminate() }
        target.startTimeMs -= 1
        #expect(throws: ProcessActions.Refusal.gone) { try ProcessActions.quit(target, force: true) }
        #expect(process.isRunning)
    }

    @Test func othersAreRefused() throws {
        #expect(refusal(Self.row(getpid(), startTimeMs: 1)) == .metron)
        #expect(refusal(Self.row(500, startTimeMs: 1, uid: 0)) == .notYours)
        #expect(refusal(Self.row(500, startTimeMs: nil)) == .notYours) // restricted
        // `kill` takes these for whole groups of processes.
        for pid: Int32 in [1, 0, -1, -500] {
            #expect(refusal(Self.row(pid, startTimeMs: 1)) == .notYours)
            let target = ProcessActions.Target(pid: pid, startTimeMs: 1, name: "", isApp: false)
            #expect(throws: ProcessActions.Refusal.notYours) { try ProcessActions.quit(target, force: true) }
        }
        let own = ProcessActions.Target(pid: getpid(), startTimeMs: 1, name: "", isApp: false)
        #expect(throws: ProcessActions.Refusal.metron) { try ProcessActions.quit(own, force: true) }
    }

    @Test func rowsWithoutAProcess() {
        let model = Fixture.model(inspecting: nil, pinned: [], layout: .apps, exits: [Fixture.compiler])
        func refusal(_ pid: Int32) -> ProcessActions.Refusal? {
            if case .failure(let r) = ProcessActions.target(pid, in: model.arrangement) { r } else { nil }
        }
        #expect(refusal(Fixture.compiler) == .gone && refusal(99_999) == .gone)
    }

    /// An app made of processes that sleep: its main one, a crash reporter that
    /// runs on its own, and a program started from it. Only the paths are made
    /// up: macOS kills copies of its own programs at once.
    private func madeUpApp() throws -> (processes: [Process], rows: [ProcessRow], app: AppInfo) {
        let app = AppInfo(id: 7, name: "Quitter", path: "/Applications/Quitter.app")
        let paths = [app.path! + "/Contents/MacOS/Quitter", app.path! + "/Contents/Helpers/crash", "/usr/local/bin/build"]
        var processes: [Process] = [], rows: [ProcessRow] = []
        for path in paths {
            let (process, target) = try sleeper()
            var row = Self.row(target.pid, startTimeMs: target.startTimeMs)
            (row.name, row.path, row.appId) = (URL(filePath: path).lastPathComponent, path, app.id)
            processes.append(process)
            rows.append(row)
        }
        return (processes, rows, app)
    }

    /// Whether the user picks the app's row or its main process in the tree.
    @Test(arguments: [ProcessLayout.apps, .tree]) func forceQuitEndsTheWholeApp(_ layout: ProcessLayout) throws {
        let (processes, rows, app) = try madeUpApp()
        defer { processes.forEach { if $0.isRunning { $0.terminate() } } }
        var query = ProcessQuery()
        (query.layout, query.scope) = (layout, .all)
        let arrangement = arrange(rows, apps: [app], query: query)
        let main = rows[0].pid
        let target = try ProcessActions.target(layout == .apps ? app.rowId : main, in: arrangement) { pid, bundle in
            pid == main && bundle == app.path
        }.get()
        #expect(target.pid == main && target.helpers.map(\.pid) == [rows[1].pid] && target.others == 1)

        #expect(processes.allSatisfy { $0.isRunning })
        try ProcessActions.quit(target, force: true)
        processes[0].waitUntilExit()
        processes[1].waitUntilExit()
        #expect(processes[0].terminationStatus == SIGKILL && processes[1].terminationStatus == SIGKILL)
        #expect(processes[2].isRunning) // not part of the app, only started from it

        // A helper alone is only itself.
        let helper = try ProcessActions.target(rows[1].pid, in: arrangement) { _, _ in false }.get()
        #expect(helper.helpers.isEmpty && helper.others == 0)
    }

    /// The app is gone, its crash reporter isn't.
    @Test func leftoversCanBeQuit() throws {
        let (processes, rows, app) = try madeUpApp()
        defer { processes.forEach { if $0.isRunning { $0.terminate() } } }
        var query = ProcessQuery()
        (query.layout, query.scope) = (.apps, .all)
        func target(_ rows: [ProcessRow]) -> Result<ProcessActions.Target, ProcessActions.Refusal> {
            ProcessActions.target(app.rowId, in: arrange(rows, apps: [app], query: query))
        }
        let left = try target(Array(rows[1...])).get()
        #expect(left.pid == rows[1].pid && left.name == "Quitter" && !left.isApp && left.others == 1)
        try ProcessActions.quit(left, force: false)
        processes[1].waitUntilExit()
        #expect(processes[1].terminationStatus == SIGTERM && processes[2].isRunning)
        // Nothing of the app itself is left.
        #expect(target([rows[2]]) == .failure(.noMainProcess))
    }

    // MARK: Pause

    private func state(_ process: Process) -> ProcessActions.State? { ProcessActions.state(process.processIdentifier) }

    @Test func pausingAndResuming() throws {
        let (process, target) = try sleeper()
        defer { process.terminate() }
        #expect(ProcessActions.offer(.success(target)) == .init())
        try ProcessActions.pause(target)
        #expect(state(process)?.isPaused == true && process.isRunning)
        #expect(ProcessActions.offer(.success(target)).state.isPaused)
        try ProcessActions.resume(target)
        #expect(state(process)?.isPaused == false)
        // A pid that was given to somebody else.
        var other = target
        other.startTimeMs -= 1
        #expect(throws: ProcessActions.Refusal.gone) { try ProcessActions.pause(other) }
        #expect(state(process)?.isPaused == false)
        #expect(ProcessActions.offer(.success(other)).pauseRefusal == .gone)
    }

    /// It could never react, and Quit would seem to do nothing.
    @Test func quittingWhatIsPausedWorks() throws {
        let (process, target) = try sleeper()
        try ProcessActions.pause(target)
        try ProcessActions.quit(target, force: false)
        process.waitUntilExit()
        #expect(process.terminationStatus == SIGTERM)
    }

    @Test func anAppIsPausedWithItsHelpers() throws {
        let (processes, rows, app) = try madeUpApp()
        defer { processes.forEach { kill($0.processIdentifier, SIGKILL) } }
        var query = ProcessQuery()
        (query.layout, query.scope) = (.apps, .all)
        let target = try ProcessActions.target(app.rowId, in: arrange(rows, apps: [app], query: query)) { pid, _ in
            pid == rows[0].pid
        }.get()
        try ProcessActions.pause(target)
        // What was only started from it goes on.
        #expect(processes.map { state($0)?.isPaused } == [true, true, false])
        try ProcessActions.resume(target)
        #expect(processes.map { state($0)?.isPaused } == [false, false, false])
    }

    @Test func macOSItselfIsNeverPaused() throws {
        for path in [
            "/System/Library/CoreServices/Finder.app/Contents/MacOS/Finder", "/usr/libexec/secd", "/usr/sbin/cfprefsd",
            "/System/Library/Frameworks/WebKit.framework/x", "/Library/Apple/System/Library/x", nil,
        ] { #expect(ProcessActions.isPartOfMacOS(path)) }
        for path in [
            "/Applications/Orbit.app/Contents/MacOS/Orbit", "/usr/bin/make", "/bin/sleep", "/opt/homebrew/bin/node",
            "/System/Applications/Notes.app/Contents/MacOS/Notes",
            "/System/Volumes/Preboot/Cryptexes/App/System/Applications/Safari.app/Contents/MacOS/Safari",
        ] { #expect(!ProcessActions.isPartOfMacOS(path)) }

        var (process, target) = try sleeper()
        defer { process.terminate() }
        target.path = "/usr/libexec/something"
        #expect(throws: ProcessActions.Refusal.partOfMacOS) { try ProcessActions.pause(target) }
        #expect(state(process)?.isPaused == false)
        let offer = ProcessActions.offer(.success(target))
        #expect(offer.pauseRefusal == .partOfMacOS && offer.refusal == nil)
        // Something else stopped it: that can be undone.
        kill(target.pid, SIGSTOP)
        #expect(ProcessActions.offer(.success(target)).pauseRefusal == nil)
        try ProcessActions.resume(target)
        #expect(state(process)?.isPaused == false)
    }

    @Test func othersCannotBePausedNorSlowedDown() {
        for pid: Int32 in [1, 0, -1, getpid()] {
            let target = ProcessActions.Target(pid: pid, startTimeMs: 1, name: "", isApp: false, path: "/bin/x")
            let refusal: ProcessActions.Refusal = pid == getpid() ? .metron : .notYours
            #expect(throws: refusal) { try ProcessActions.pause(target) }
            #expect(throws: refusal) { try ProcessActions.setBackground(true, for: target) }
            #expect(ProcessActions.offer(.success(target)).refusal == refusal)
        }
    }

    // MARK: Background Mode

    /// A shell that starts another one, which starts a third. They print
    /// their pids and then wait.
    private func family() throws -> (process: Process, target: ProcessActions.Target, children: [Int32]) {
        let process = Process(), output = Pipe()
        process.executableURL = URL(filePath: "/bin/sh")
        process.arguments = ["-c", "sh -c 'echo $$; sleep 60 & echo $!; wait' & wait"]
        process.standardOutput = output
        try process.run()
        var text = ""
        while text.split(separator: "\n").count < 2 || !text.hasSuffix("\n") {
            text += String(decoding: output.fileHandleForReading.availableData, as: UTF8.self)
        }
        var info = proc_bsdinfo()
        let size = Int32(MemoryLayout<proc_bsdinfo>.size)
        try #require(proc_pidinfo(process.processIdentifier, PROC_PIDTBSDINFO, 0, &info, size) == size)
        let start = info.pbi_start_tvsec * 1000 + info.pbi_start_tvusec / 1000
        let target = try ProcessActions.target(Self.row(process.processIdentifier, startTimeMs: start)).get()
        return (process, target, text.split(separator: "\n").compactMap { Int32($0) })
    }

    @Test func backgroundModeReachesWhatItStarted() throws {
        let (process, target, children) = try family()
        defer { (children + [process.processIdentifier]).forEach { kill($0, SIGKILL) } }
        #expect(children.count == 2)
        let all = [target.pid] + children
        try ProcessActions.setBackground(true, for: target)
        #expect(all.map { ProcessActions.state($0)?.background } == [.on, .on, .on])
        // Not Metron, whose child this is.
        #expect(ProcessActions.state(getpid())?.background == .off)
        try ProcessActions.setBackground(false, for: target)
        #expect(all.map { ProcessActions.state($0)?.background } == [.off, .off, .off])
    }

    /// `taskpolicy -b` makes the program ask for it itself.
    @Test func whatAProcessChoseItselfStays() throws {
        let process = Process(), output = Pipe(), input = Pipe()
        process.executableURL = URL(filePath: "/usr/sbin/taskpolicy")
        process.arguments = ["-b", "/bin/sh", "-c", "echo; read _"]
        (process.standardOutput, process.standardInput) = (output, input)
        try process.run()
        defer { process.terminate() }
        _ = output.fileHandleForReading.availableData
        #expect(state(process)?.background == .chosen)
    }

    // MARK: From the app

    /// A model whose list has one process of ours in it.
    private func model(_ target: ProcessActions.Target) -> MetronModel {
        let model = MetronModel(thermal: .nominal)
        model.query = ProcessQuery(scope: .all, layout: .flat)
        model.alertRules = []
        apply(target, to: model)
        model.selectedPid = target.pid
        return model
    }

    private func apply(_ target: ProcessActions.Target, to model: MetronModel) {
        var snapshot = Fixture.snapshot()
        snapshot.apps = []
        snapshot.processes = [Self.row(target.pid, startTimeMs: target.startTimeMs)]
        model.apply(
            .init(snapshot: snapshot, events: [], duration: .zero, recording: nil, qosTimes: []),
            inspecting: nil, thermal: .nominal
        )
    }

    @Test func theModelRemembersWhatItPaused() throws {
        let (process, target) = try sleeper()
        defer { process.terminate() }
        let model = model(target)
        #expect(model.offer == .init() && model.paused.isEmpty)
        model.setPaused(target.pid, true)
        #expect(state(process)?.isPaused == true)
        #expect(model.paused.map(\.pid) == [target.pid] && model.offer?.state.isPaused == true)
        apply(target, to: model)
        #expect(model.paused.count == 1)

        // Something else resumes it.
        kill(target.pid, SIGCONT)
        apply(target, to: model)
        #expect(model.paused.isEmpty && model.offer?.state.isPaused == false)

        model.setPaused(target.pid, true)
        model.resumeAll()
        #expect(state(process)?.isPaused == false && model.paused.isEmpty)
        model.setBackground(target.pid, true)
        #expect(model.offer?.state.background == .on)
        model.setBackground(target.pid, false)
        #expect(state(process)?.background == .off)
        #expect(model.eventLog.entries.map(\.event.detail) == [
            "you paused it", "you paused it", "you resumed it",
            "you turned Background Mode on", "you turned Background Mode off",
        ])
        #expect(model.eventLog.entries.allSatisfy { $0.event.kind == .action && $0.event.pid == target.pid })
    }

    @Test func quittingMetronResumesWhatItPaused() throws {
        let (process, target) = try sleeper()
        let (other, otherTarget) = try sleeper()
        defer { [process, other].forEach { kill($0.processIdentifier, SIGKILL) } }
        // Not paused here, so not Metron's to resume.
        kill(otherTarget.pid, SIGSTOP)
        let model = model(target)
        model.setPaused(target.pid, true)
        NotificationCenter.default.post(name: NSApplication.willTerminateNotification, object: nil)
        #expect(state(process)?.isPaused == false && model.paused.isEmpty)
        #expect(state(other)?.isPaused == true)
    }

    @Test func theQuestionSaysWhatHappens() {
        func text(_ name: String = "Orbit", isApp: Bool = true, others: Int = 0, force: Bool = false) -> NSAlert {
            ProcessActions.confirmation(
                .init(pid: 2101, startTimeMs: 1, name: name, isApp: isApp, others: others), force: force
            )
        }
        #expect(text().messageText == "Quit “Orbit”?")
        #expect(text().informativeText == "PID 2101. It may ask you to save your changes first.")
        #expect(text(others: 58).informativeText.contains("58 other processes"))
        #expect(text(isApp: false).informativeText.contains("may lose"))
        #expect(text("loginwindow").informativeText.contains("logs you out"))
        func whole(_ helpers: Int, others: Int, force: Bool) -> String {
            let helpers = (0..<helpers).map { ProcessActions.Helper(pid: 3000 + Int32($0), startTimeMs: 1) }
            return ProcessActions.confirmation(
                .init(pid: 2101, startTimeMs: 1, name: "Orbit", isApp: true, helpers: helpers, others: others),
                force: force
            ).informativeText
        }
        #expect(whole(3, others: 2, force: false).hasSuffix("5 other processes belong to it and normally end with it."))
        #expect(whole(3, others: 0, force: true).hasSuffix("Its 3 other processes are ended too."))
        #expect(whole(1, others: 2, force: true)
            .hasSuffix("Its other process is ended too. 2 more were started from it and may end with it."))
        let force = text(force: true)
        #expect(force.messageText == "Force “Orbit” to quit?")
        // Return cancels.
        #expect(force.buttons.map(\.title) == ["Force Quit", "Cancel"])
        #expect(force.buttons.map(\.keyEquivalent) == ["", "\r"])
    }
}
