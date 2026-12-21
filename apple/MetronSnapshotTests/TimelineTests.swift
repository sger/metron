import AppKit
import Foundation
import MetronKit
import SwiftUI
import Testing

/// What the Timeline does, against the made-up history. The clicks and
/// drags go straight to an off-screen window, never through the pointer.
@Suite(.serialized) @MainActor struct TimelineTests {
    /// The last hour, 9:00 to 10:00.
    private func model() async -> TimelineModel {
        let model = TimelineModel(folder: HistoryFixture.folder, clock: { Fixture.now })
        await model.goToNow()
        return model
    }

    /// `minutes` after 9:00.
    private func at(_ minutes: Double) -> Date { Fixture.now.addingTimeInterval((minutes - 60) * 60) }

    private func shownMoment(_ model: TimelineModel) -> Date? { model.moment.map { Date(ms: $0.timeMs) } }

    // MARK: Moving

    @Test func earlierStopsFollowingAndLaterCatchesUpAgain() async {
        let model = await model()
        #expect(model.range.follows && !model.canMoveLater)
        await model.move(-1)
        #expect(model.range.from == at(-60) && model.range.to == at(0))
        #expect(!model.range.follows && model.canMoveLater)
        #expect(model.shownRange == model.range)
        await model.move(1)
        #expect(model.range.follows && model.range.to == Fixture.now)
    }

    @Test func aLongerSpanKeepsTheEndInView() async {
        let model = await model()
        await model.move(-2)
        await model.show(.day)
        #expect(model.range.to == at(-60) && model.range.length == 86_400)
    }

    /// Two weeks back there is nothing; the button there leads to 10:00.
    @Test func theLastRecordIsFoundFromAnEmptyStretch() async {
        let model = await model()
        await model.show(.week)
        await model.move(-1)
        #expect(model.graph?.points.isEmpty == true && !model.isEmpty)
        await model.goToLastRecord()
        #expect(model.graph?.points.isEmpty == false)
        #expect(abs(model.range.to.timeIntervalSince(Fixture.now)) <= 2)
    }

    // MARK: Selecting

    @Test func steppingGoesToTheNextRecordAndOverGaps() async {
        let model = await model()
        await model.select(HistoryFixture.spike)
        #expect(shownMoment(model) == HistoryFixture.spike && model.totals == nil)
        #expect(model.moment?.processes.first?.name == "syncd")
        await model.step(forward: true)
        #expect(shownMoment(model) == HistoryFixture.spike.addingTimeInterval(2))
        await model.step(forward: false)
        #expect(shownMoment(model) == HistoryFixture.spike)

        // Nothing was recorded from 9:12 to 9:18.
        await model.select(at(12))
        await model.step(forward: true)
        #expect(shownMoment(model) == at(18).addingTimeInterval(2))
    }

    @Test func steppingOutOfTheGraphMovesIt() async {
        let model = await model()
        await model.select(at(20)...at(30))
        await model.zoomToSelection()
        await model.select(at(30))
        await model.step(forward: true)
        #expect(shownMoment(model) == at(30).addingTimeInterval(2))
        #expect(model.range.length == 600)
        #expect((model.range.from...model.range.to).contains(at(30).addingTimeInterval(2)))
    }

    @Test func zoomShowsTheSelectionAndClearBringsBackTheTotals() async {
        let model = await model()
        let whole = model.totals
        #expect(whole?.rows.isEmpty == false)
        await model.select(at(34)...at(45))
        #expect(model.totalsRange == at(34)...at(45))
        #expect(model.totals?.coveredMs == 11 * 60_000)
        await model.clearSelection()
        #expect(model.selection == .nothing && model.totals == whole)

        await model.select(at(34)...at(45))
        await model.zoomToSelection()
        #expect(model.selection == .nothing && !model.range.follows)
        #expect(model.range.from == at(34) && model.range.to == at(45))
        #expect(model.totals?.coveredMs == 11 * 60_000)
    }

    // MARK: Files

    @Test func aBrokenFileLeavesTheHistoryOnScreen() async throws {
        let model = await model()
        let (range, totals) = (model.range, model.totals)
        let file = FileManager.default.temporaryDirectory.appending(path: "metron-broken-\(UUID()).csv")
        try "name,colour\napple,red\n".write(to: file, atomically: true, encoding: .utf8)
        defer { try? FileManager.default.removeItem(at: file) }
        await model.open(recording: file)
        #expect(model.error?.contains(file.lastPathComponent) == true)
        #expect(model.recording == nil && model.range == range)
        // Still reading the history, not the file.
        await model.goToNow()
        #expect(model.totals == totals)
    }

    @Test func aRecordingOpensWholeAndClosesToTheHistory() async {
        let model = await model()
        await model.open(recording: HistoryFixture.recording)
        #expect(model.recording == HistoryFixture.recording && model.error == nil)
        #expect(model.range.to == at(40) && !model.canMoveEarlier && !model.canMoveLater)
        #expect(model.totals?.partial == true)
        await model.closeRecording()
        #expect(model.recording == nil && model.range.follows && model.graph?.events.isEmpty == false)
    }

    // MARK: Pointer

    /// Where a time is in the graph of a 1040-point window. The pictures
    /// show the same layout.
    private func x(_ time: Date) -> CGFloat {
        12 + 978 * time.timeIntervalSince(at(0)) / 3600
    }

    @Test func clickingNextToAMarkSelectsItsRecord() async {
        let screen = Screen(await model())
        screen.click(x: x(HistoryFixture.spike) + 4)
        await screen.wait { $0.moment != nil }
        #expect(screen.model.selection == .moment(HistoryFixture.spike))
        #expect(shownMoment(screen.model) == HistoryFixture.spike)
    }

    @Test func draggingSelectsWholeMinutes() async {
        let screen = Screen(await model())
        screen.drag(from: x(at(34.4)), to: x(at(44.6)))
        await screen.wait { $0.selection != .nothing && $0.totalsRange == at(34)...at(45) }
        #expect(screen.model.selection == .range(at(34)...at(45)))
        #expect(screen.model.drag == nil)
        #expect(screen.model.totals?.coveredMs == 11 * 60_000)
    }

    /// Backwards works too.
    @Test func draggingToTheLeftSelectsTheSame() async {
        let screen = Screen(await model())
        screen.drag(from: x(at(44.6)), to: x(at(34.4)))
        await screen.wait { $0.selection != .nothing }
        #expect(screen.model.selection == .range(at(34)...at(45)))
    }
}

/// The Timeline in a window far outside every screen. It has to be ordered
/// in: SwiftUI's gestures ignore events in a window that never was.
@MainActor private final class Screen {
    let model: TimelineModel
    private let window: NSWindow
    /// Inside the load graph, from the window's bottom.
    private static let graphY: CGFloat = 640 - 160

    init(_ model: TimelineModel) {
        self.model = model
        let host = NSHostingView(rootView: TimelineScreen(model: model).frame(width: 1040, height: 640))
        host.frame = NSRect(x: 0, y: 0, width: 1040, height: 640)
        let frame = host.frame.offsetBy(dx: -20_000, dy: -20_000)
        window = NSWindow(contentRect: frame, styleMask: .borderless, backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        window.contentView = host
        window.orderFrontRegardless()
        for _ in 0..<10 { settle() }
    }

    isolated deinit {
        window.contentView = nil
        window.close()
    }

    func settle() {
        window.contentView?.layoutSubtreeIfNeeded()
        RunLoop.main.run(until: Date(timeIntervalSinceNow: 0.02))
    }

    func click(x: CGFloat) {
        send(.leftMouseDown, x)
        send(.leftMouseUp, x)
    }

    func drag(from: CGFloat, to: CGFloat) {
        send(.leftMouseDown, from)
        for step in 1...5 { send(.leftMouseDragged, from + (to - from) * CGFloat(step) / 5) }
        send(.leftMouseUp, to)
    }

    /// Lets the model read until `done`, for at most two seconds.
    func wait(_ done: (TimelineModel) -> Bool) async {
        for _ in 0..<100 where !done(model) { try? await Task.sleep(for: .milliseconds(20)) }
    }

    private func send(_ type: NSEvent.EventType, _ x: CGFloat) {
        let event = NSEvent.mouseEvent(
            with: type, location: NSPoint(x: x, y: Self.graphY), modifierFlags: [],
            timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: window.windowNumber,
            context: nil, eventNumber: 0, clickCount: 1, pressure: type == .leftMouseUp ? 0 : 1
        )!
        window.sendEvent(event)
        settle()
    }
}
