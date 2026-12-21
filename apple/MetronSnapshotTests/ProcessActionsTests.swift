import AppKit
import Foundation
import MetronKit
import Testing

/// Quitting, against processes these tests start themselves.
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
        // Nothing that runs here is Orbit's main process.
        #expect(refusal(Fixture.orbit) == .noMainProcess)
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
        let force = text(force: true)
        #expect(force.messageText == "Force “Orbit” to quit?")
        // Return cancels.
        #expect(force.buttons.map(\.title) == ["Force Quit", "Cancel"])
        #expect(force.buttons.map(\.keyEquivalent) == ["", "\r"])
    }
}
