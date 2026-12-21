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

    /// From the live window: a click on its graph, or later an alert.
    @Test func aMomentOpensInItsHour() async {
        let model = await model()
        await model.open(recording: HistoryFixture.recording)
        await model.open(at(57))
        #expect(model.recording == nil && model.range.follows)
        #expect(shownMoment(model) == at(57) && model.selection == .moment(at(57)))
        // Longer ago the hour is around it.
        await model.open(at(-90))
        #expect(!model.range.follows && model.range.length == 3600)
        #expect(model.range.from == at(-120) && model.range.to == at(-60))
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

    @Test func clickingTheLiveGraphSaysWhichMoment() {
        var opened: [Date] = []
        let live = Fixture.model()
        let graph = HistoryGraph(
            history: live.systemHistory, pinned: [], events: live.eventLog, recordings: [],
            openMoment: { time, _ in opened.append(time) }
        )
        let window = OffscreenWindow(graph, width: 640, height: 200)
        window.click(x: 300, y: 100)
        window.click(x: 400, y: 100)
        window.click(x: 20, y: 100) // through the legend
        #expect(opened.count == 3)
        guard opened.count == 3 else { return }
        #expect(opened[0] < opened[1] && opened[2] < opened[0])
        #expect(live.systemHistory.points.map(\.time).contains(opened[1]))
    }

    @Test func clickingATileOpensAndClosesItsDetails() {
        var tile: Tile?
        let live = Fixture.model()
        let row = TilesRow(
            snapshot: live.snapshot!, history: live.systemHistory, hidden: [.cores],
            open: Binding(get: { tile }, set: { tile = $0 })
        )
        let window = OffscreenWindow(row.fixedSize(horizontal: true, vertical: false), width: 700, height: 180)
        // Centred: GPU, memory, network above disk, power.
        let left = (700 - TilesRow.width(for: live.snapshot!, hidden: [.cores])) / 2
        window.click(x: left + 20, y: 90)
        #expect(tile == .gpu)
        window.click(x: left + 20, y: 90)
        #expect(tile == nil)
        window.click(x: left + 260, y: 140)
        #expect(tile == .network)
        tile = nil
        window.click(x: left + 260, y: 30)
        #expect(tile == .disk)
    }

    /// Where a time is in the graph of a 1040-point window. The pictures
    /// show the same layout.
    private func x(_ time: Date) -> CGFloat {
        12 + 972 * time.timeIntervalSince(at(0)) / 3600
    }

    @Test func clickingNextToAMarkSelectsItsRecord() async {
        let screen = Screen(await model())
        screen.click(x: x(HistoryFixture.spike) + 4)
        await screen.wait { $0.moment != nil }
        #expect(screen.model.selection == .moment(HistoryFixture.spike))
        #expect(shownMoment(screen.model) == HistoryFixture.spike)
        await screen.wait { !$0.lines.all.isEmpty }
        #expect(screen.model.drawn.names == ["syncd"] && screen.model.lines.all.first?.points.isEmpty == false)
    }

    @Test func clickingANameDrawsIt() async {
        let screen = Screen(await model())
        // The table's first row.
        screen.click(x: 60, y: 640 - 418)
        await screen.wait { !$0.lines.all.isEmpty }
        #expect(screen.model.drawn.names == ["compiler"])
    }

    // MARK: Lines of processes

    @Test func linesFollowTheRangeAndTheFigure() async {
        let model = await model()
        await model.toggle("Quill")
        #expect(model.lines.figure == .cpu && model.lines.all.map(\.name) == ["Quill"])
        // Nothing was recorded from 9:12 to 9:18, so there are two parts.
        #expect(Set(model.lines.all[0].points.map(\.segment)) == [0, 1])
        await model.show(.network)
        #expect(model.lines.figure == .network && model.lines.all[0].points.first?.value.avg == 27_000)
        await model.show(.week)
        #expect(model.lines.all[0].points.first.map { $0.timeMs < at(-6 * 1440).ms } == true)
        await model.toggle("Quill")
        #expect(model.lines.all.isEmpty && model.drawn.isEmpty)
    }

    @Test func anAlertDrawsTheNamesItsPatternMeant() async {
        let model = await model()
        await model.toggle("Tuner")
        await model.show(.gpu)
        await model.open(at(38), about: ["COMP*"])
        #expect(model.drawn.names == ["Tuner", "compiler"] && model.figure == .cpu)
        #expect(model.selection == .moment(at(38)) && model.lines.all.count == 2)
        // The next one takes its place, not that of what the user chose.
        await model.open(HistoryFixture.spike, about: ["syncd"])
        #expect(model.drawn.names == ["Tuner", "syncd"])
        // A pattern that finds nothing isn't a name.
        await model.open(HistoryFixture.gap, about: ["x*"])
        #expect(model.drawn.names == ["Tuner"])
        await model.show(.processes(["Quill"]))
        #expect(model.drawn.names == ["Tuner", "Quill"])
        await model.open(recording: HistoryFixture.recording)
        #expect(model.drawn.isEmpty)
    }

    @Test func anAlertSurvivesItsNotification() {
        let alert = MetronEvent(time: at(38), kind: .alert, name: "comp*", detail: "≥ 400% CPU for 30 s")
        #expect(Notifier.alert(Notifier.userInfo(alert)) == alert)
        #expect(Notifier.alert([:]) == nil)
    }

    // MARK: The strip

    @Test func theStripShowsAWeekAndTheRecordingItsFile() async {
        let model = await model()
        #expect(model.overview == nil)
        await model.loadOverview()
        #expect(model.overview?.span == at(60 - 7 * 1440)...at(60))
        #expect(model.overview?.view.gaps.isEmpty == false)
        await model.open(recording: HistoryFixture.recording)
        #expect(model.overview?.span == model.recordingExtent)
        #expect(model.overview?.view.points.isEmpty == false)
        await model.closeRecording()
        #expect(model.overview?.span.upperBound == Fixture.now)
    }

    @Test func nothingRecordedHasNoStrip() async {
        let nowhere = FileManager.default.temporaryDirectory.appending(path: "metron-none-\(UUID())")
        let model = TimelineModel(folder: nowhere, clock: { Fixture.now })
        await model.goToNow()
        await model.loadOverview()
        #expect(model.isEmpty && model.overview == nil)
        // A drag that comes too late changes nothing.
        let range = model.range
        await model.drag(.window, by: -600, since: range)
        #expect(model.range == range)
    }

    @Test func theStripsWindowCanAlwaysBeHeld() {
        let day = StripPlace(span: at(60 - 1440)...at(60), width: 960)
        #expect(day.x(at(0)) == 920 && day.time(920) == at(0))
        // Six hours: edges at 480 and 720.
        let range = TimelineRange(from: at(60 - 720), to: at(60 - 360))
        #expect(day.window(range) == 480...720)
        #expect(day.grip(at: 474, of: range) == .start && day.grip(at: 486, of: range) == .start)
        #expect(day.grip(at: 600, of: range) == .window)
        #expect(day.grip(at: 714, of: range) == .end && day.grip(at: 726, of: range) == .end)
        #expect(day.grip(at: 470, of: range) == nil && day.grip(at: 730, of: range) == nil)
        // A minute would be less than a point wide.
        let minute = TimelineRange(from: at(59), to: at(60))
        #expect(day.window(minute) == 950...960)
        #expect(day.grip(at: 955, of: minute) == .window && day.grip(at: 945, of: minute) == .start)
        // Older than the strip: still there, at its left end.
        let old = TimelineRange(from: at(-5000), to: at(-4900))
        #expect(day.window(old) == 0...10)
    }

    @Test func draggingTheStripMovesAndZooms() async {
        let model = await model()
        await model.show(.day)
        await model.loadOverview()
        let screen = Screen(model)
        // A week is 972 points wide, so a day is 139 and ends at 984.
        let day: CGFloat = 972 / 7
        screen.drag(from: 984 - day / 2, to: 984 - day * 1.5, y: Screen.stripY)
        await screen.wait { abs($0.range.to.timeIntervalSince(at(60 - 1440))) < 1 && $0.shownRange == $0.range }
        #expect(abs(model.range.to.timeIntervalSince(at(60 - 1440))) < 1)
        #expect(abs(model.range.length - 86_400) < 1 && !model.range.follows)
        #expect(model.shownRange == model.range && model.selection == .nothing)

        // Its left edge, another day to the left.
        screen.drag(from: 984 - day * 2, to: 984 - day * 3, y: Screen.stripY)
        await screen.wait { $0.range.length > 86_401 && abs($0.range.length - 2 * 86_400) < 1 }
        #expect(abs(model.range.length - 2 * 86_400) < 1)
        #expect(abs(model.range.to.timeIntervalSince(at(60 - 1440))) < 1)

        // Beside it: its middle goes there.
        screen.click(x: 12 + day * 1.5, y: Screen.stripY)
        await screen.wait { $0.range.to < at(60 - 4 * 1440) }
        #expect(abs(model.range.from.timeIntervalSince(at(60 - 6.5 * 1440))) < 1)

        // As far right as it goes, it follows now again.
        screen.drag(from: 12 + day * 1.5, to: 984, y: Screen.stripY)
        await screen.wait { $0.range.follows }
        #expect(model.range.follows && model.range.to == Fixture.now)
    }

    /// Now moves on between two readings.
    @Test func pressingTheStripsWindowKeepsFollowing() async {
        var now = Fixture.now
        let model = TimelineModel(folder: HistoryFixture.folder, clock: { now })
        await model.goToNow()
        await model.loadOverview()
        now += 4
        let range = model.range
        await model.drag(.window, by: 0, since: range)
        #expect(model.range == range && range.follows)
        await model.drag(.start, by: -600, since: range)
        #expect(model.range.follows && model.range.length == 4200)
        await model.drag(.window, by: -600, since: range)
        #expect(!model.range.follows)
    }

    // MARK: Zooming

    @Test func zoomingReadsTheLastRangeAskedFor() async {
        let model = await model()
        await withTaskGroup(of: Void.self) { group in
            for _ in 0..<10 { group.addTask { await model.zoom(by: 0.8, at: 0.5) } }
        }
        #expect(abs(model.range.length - 3600 * pow(0.8, 10)) < 0.01)
        #expect(model.shownRange == model.range && !model.range.follows)
        let middle = model.range.from.addingTimeInterval(model.range.length / 2)
        #expect(abs(middle.timeIntervalSince(at(30))) < 0.01)
    }

    @Test func onlyPinchesAndCommandScrollsZoom() {
        #expect(ZoomCatcher.factor(.scrollWheel, deltaY: 30) == nil)
        #expect(ZoomCatcher.factor(.leftMouseDown, command: true) == nil)
        #expect(ZoomCatcher.factor(.scrollWheel, deltaY: 30, command: true)! < 1)
        #expect(ZoomCatcher.factor(.scrollWheel, deltaY: -1, isPrecise: false, command: true)! > 1)
        // Spread fingers show less time.
        #expect(ZoomCatcher.factor(.magnify, magnification: 0.1)! < 1)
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

/// The Timeline in an off-screen window.
@MainActor private final class Screen {
    let model: TimelineModel
    private let window: OffscreenWindow
    /// Inside the load graph, from the window's bottom.
    static let graphY: CGFloat = 640 - 160
    static let stripY: CGFloat = 640 - 317

    init(_ model: TimelineModel) {
        self.model = model
        window = OffscreenWindow(TimelineScreen(model: model), width: 1040, height: 640)
    }

    func click(x: CGFloat, y: CGFloat = Screen.graphY) { window.click(x: x, y: y) }

    func drag(from: CGFloat, to: CGFloat, y: CGFloat = Screen.graphY) {
        window.send(.leftMouseDown, x: from, y: y)
        for step in 1...5 { window.send(.leftMouseDragged, x: from + (to - from) * CGFloat(step) / 5, y: y) }
        window.send(.leftMouseUp, x: to, y: y)
    }

    /// Lets the model read until `done`, for at most two seconds.
    func wait(_ done: (TimelineModel) -> Bool) async {
        for _ in 0..<100 where !done(model) { try? await Task.sleep(for: .milliseconds(20)) }
    }
}
