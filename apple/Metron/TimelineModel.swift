import Foundation
import MetronKit
import Observation

/// Reads the history off the main thread.
actor TimelineActor {
    private var timeline: Timeline

    init(folder: URL) {
        timeline = Timeline.history(folder: folder.path)
    }

    func open(folder: URL) {
        timeline = Timeline.history(folder: folder.path)
    }

    func open(recording: URL) throws {
        timeline = try Timeline.recording(path: recording.path)
    }

    func extent() throws -> ClosedRange<Date>? {
        try timeline.extent().map { Date(ms: $0.fromMs)...Date(ms: $0.toMs) }
    }

    /// CPU over all of `span`, for the strip.
    func overview(_ span: ClosedRange<Date>) throws -> HistoryView {
        try timeline.view(fromMs: span.lowerBound.ms, toMs: span.upperBound.ms, points: 400)
    }

    /// The graph, and a line in it for each of `names`.
    func view(
        _ range: TimelineRange, names: [String], figure: Figure
    ) throws -> (graph: HistoryView, lines: [ProcessLine]) {
        let (from, to, points) = (range.from.ms, range.to.ms, UInt32(600))
        let graph = try timeline.view(fromMs: from, toMs: to, points: points)
        let lines = names.isEmpty ? [] : try timeline.processLines(
            names: names, figure: figure, fromMs: from, toMs: to, points: points
        )
        return (graph, lines)
    }

    /// The names an alert's pattern, or a plain name, stood for at `time`.
    func names(_ pattern: String, at time: Date) throws -> [String] {
        try timeline.namesMatching(pattern: pattern, timeMs: time.ms)
    }

    func moment(_ time: Date) throws -> HistoryMoment? {
        try timeline.moment(timeMs: time.ms)
    }

    func step(_ time: Date, forward: Bool) throws -> Date? {
        try timeline.step(timeMs: time.ms, forward: forward).map(Date.init(ms:))
    }

    func totals(_ range: ClosedRange<Date>) throws -> HistoryTotals {
        try timeline.totals(fromMs: range.lowerBound.ms, toMs: range.upperBound.ms)
    }
}

extension Date {
    init(ms: UInt64) { self.init(timeIntervalSince1970: Double(ms) / 1000) }
    var ms: UInt64 { UInt64(max(0, (timeIntervalSince1970 * 1000).rounded())) }
}

/// Where the background recorder writes. `-history <folder>` on the command
/// line shows another one, for tests and made-up histories.
enum HistoryFolder {
    private static var argument: String? {
        UserDefaults.standard.volatileDomain(forName: UserDefaults.argumentDomain)["history"] as? String
    }

    static var isElsewhere: Bool { argument != nil }

    static var url: URL {
        if let argument { return URL(filePath: argument, directoryHint: .isDirectory) }
        return .applicationSupportDirectory.appending(path: "Metron/history", directoryHint: .isDirectory)
    }
}

/// What the Timeline window shows, and what is selected in it.
@MainActor @Observable
final class TimelineModel {
    enum Selection: Equatable {
        case nothing
        case moment(Date)
        case range(ClosedRange<Date>)
    }

    struct Lines: Equatable {
        var figure = Figure.cpu
        var all: [ProcessLine] = []
    }

    /// Everything that was recorded, up to a week, for the strip.
    struct Overview: Equatable {
        let span: ClosedRange<Date>
        let view: HistoryView
        /// The CPU % that fills the strip's height. Most of the time a Mac is
        /// nearly idle, which would be flat on a scale up to 100 %.
        let top: Double

        init(span: ClosedRange<Date>, view: HistoryView) {
            (self.span, self.view) = (span, view)
            top = min(max(view.points.lazy.map(\.cpuPct.max).max() ?? 0, 25), 100)
        }
    }

    private(set) var range: TimelineRange
    /// The part `graph` was read for; it trails `range` while loading.
    private(set) var shownRange: TimelineRange
    private(set) var graph: HistoryView?
    private(set) var overview: Overview?
    /// Process names drawn as lines.
    private(set) var drawn = DrawnNames()
    /// What the graph shows of them.
    private(set) var figure = Figure.cpu
    /// Their lines. Like `graph` they trail what was asked for.
    private(set) var lines = Lines()
    private(set) var selection = Selection.nothing
    /// The selected moment's record; nil also when nothing was recorded.
    private(set) var moment: HistoryMoment?
    /// Totals of the selected range, or of everything visible.
    private(set) var totals: HistoryTotals?
    private(set) var totalsRange: ClosedRange<Date>?
    private(set) var error: String?
    /// Nothing has ever been recorded.
    private(set) var isEmpty = false
    /// The open CSV file; nil while it shows this Mac's history.
    private(set) var recording: URL?
    /// The first and last record of `recording`.
    private(set) var recordingExtent: ClosedRange<Date>?

    /// The part of the graph the pointer is dragging over. Only the thin
    /// layer above the graph reads it, so dragging never redraws the graph.
    var drag: ClosedRange<Date>?

    @ObservationIgnored private let reader: TimelineActor
    @ObservationIgnored private let folder: URL
    @ObservationIgnored private let clock: @MainActor () -> Date
    /// Answers to older questions are dropped.
    @ObservationIgnored private var question = 0
    @ObservationIgnored private var selectionQuestion = 0
    /// Zooming asks for a new graph many times a second; it reads one after
    /// the other and skips those that are already out of date.
    @ObservationIgnored private var isZooming = false
    @ObservationIgnored private var zoomedAgain = false

    init(folder: URL = HistoryFolder.url, clock: @escaping @MainActor () -> Date = { .now }) {
        self.folder = folder
        self.clock = clock
        reader = TimelineActor(folder: folder)
        let hour = TimelineRange(.hour, endingAt: clock())
        (range, shownRange) = (hour, hour)
    }

    var now: Date { clock() }

    /// Where ▶ stops: now, or the recording's end.
    private var limit: Date { recordingExtent?.upperBound ?? now }
    var canMoveLater: Bool { recording == nil ? !range.follows : range.to < limit }
    var canMoveEarlier: Bool { recordingExtent.map { range.from > $0.lowerBound } ?? true }

    // MARK: Moving

    func show(_ span: TimelineRange.Span) async {
        // Keep the end in view, unless that is now.
        let next = TimelineRange(span, endingAt: range.to)
        await go(range.follows ? TimelineRange(span, endingAt: now) : next.moved(0, limit: now))
    }

    func move(_ steps: Int) async {
        await go(range.moved(steps, limit: limit, following: recording == nil))
    }

    func goToNow() async {
        await go(range.endingNow(now))
    }

    func showAll() async {
        guard let all = recordingExtent else { return }
        await go(TimelineRange(from: all.lowerBound, to: all.upperBound))
    }

    /// The last thing recorded, when the visible time has nothing.
    func goToLastRecord() async {
        guard let last = try? await reader.extent()?.upperBound else { return }
        await go(TimelineRange(from: last.addingTimeInterval(-range.length), to: last))
    }

    func zoomToSelection() async {
        guard case let .range(part) = selection else { return }
        selection = .nothing
        await go(TimelineRange(from: part.lowerBound, to: min(part.upperBound, limit)))
    }

    /// Shows `factor` times as much time. The moment at `share` of the
    /// graph's width stays where it is.
    func zoom(by factor: Double, at share: Double) async {
        await show(range.zoomed(by: factor, at: share, limit: limit, earliest: recordingExtent?.lowerBound))
    }

    /// The strip's window or one of its edges was dragged, since `start`.
    func drag(_ grip: TimelineRange.Grip, by seconds: TimeInterval, since start: TimelineRange) async {
        guard let earliest = overview?.span.lowerBound else { return }
        await show(start.dragged(grip, by: seconds, earliest: earliest, limit: limit, following: recording == nil))
    }

    /// Where a click in the strip puts the window.
    func centered(on time: Date) -> TimelineRange {
        range.centered(
            on: time, earliest: overview?.span.lowerBound ?? range.from, limit: limit, following: recording == nil
        )
    }

    /// Reads one graph at a time and skips the ranges that are out of date by
    /// then, because the pointer moves faster than graphs can be read.
    private func show(_ next: TimelineRange) async {
        guard next != range else { return }
        range = next
        zoomedAgain = true
        if isZooming { return }
        isZooming = true
        while zoomedAgain {
            zoomedAgain = false
            await load()
        }
        isZooming = false
    }

    private func go(_ next: TimelineRange) async {
        range = next
        await load()
    }

    /// Keeps a range that ends now up to date, until cancelled.
    func follow() async {
        await load()
        await loadOverview()
        while !Task.isCancelled {
            try? await Task.sleep(for: .seconds(range.refreshSeconds))
            if Task.isCancelled { return }
            if isHidden {
                isBehind = true
                continue
            }
            await catchUp()
        }
    }

    /// Its window is covered, minimised or on another Space: nothing is read
    /// until it can be seen again.
    @ObservationIgnored var isHidden = false {
        didSet {
            guard !isHidden, isBehind else { return }
            isBehind = false
            Task { await catchUp() }
        }
    }
    @ObservationIgnored private var isBehind = false

    private func catchUp() async {
        if range.follows { await goToNow() } else if isEmpty { await load() }
        if overviewIsOld { await loadOverview() }
    }

    /// What was clicked in another window.
    func show(_ subject: ShowInTimeline.Subject) async {
        switch subject {
        case let .moment(time, names): await open(time, about: names)
        case let .processes(names):
            if recording != nil { await closeRecording() }
            drawn.draw(names)
            await load()
        }
    }

    /// Shows the hour around `moment` with it selected, and draws who it was
    /// about.
    func open(_ moment: Date, about names: [String] = []) async {
        if recording != nil { await closeRecording() }
        await pass(names, at: moment)
        selection = .moment(moment)
        if now.timeIntervalSince(moment) < TimelineRange.Span.hour.seconds {
            await go(TimelineRange(.hour, endingAt: now))
        } else {
            let end = moment.addingTimeInterval(TimelineRange.Span.hour.seconds / 2)
            await go(TimelineRange(.hour, endingAt: end).moved(0, limit: now, following: false))
        }
        await loadSelection()
    }

    // MARK: Selecting

    func select(_ time: Date) async {
        selection = .moment(time)
        await loadSelection()
    }

    func select(_ part: ClosedRange<Date>) async {
        selection = .range(range.selection(part.lowerBound, part.upperBound))
        await loadSelection()
    }

    func clearSelection() async {
        guard selection != .nothing else { return }
        selection = .nothing
        await loadSelection()
    }

    /// The record before or after the selected one. The graph follows when
    /// that is outside it.
    func step(forward: Bool) async {
        guard case let .moment(time) = selection else { return }
        let from = moment.map { Date(ms: $0.timeMs) } ?? time
        guard let next = try? await reader.step(from, forward: forward) else { return }
        await select(next)
        if next < range.from || next > range.to {
            let end = next.addingTimeInterval(range.length / 2)
            await go(TimelineRange(from: end.addingTimeInterval(-range.length), to: end).moved(0, limit: limit, following: false))
        }
    }

    /// A spike or an alert in the graph: its record, and its processes.
    func select(_ mark: GraphMarker) async {
        await pass(mark.names, at: mark.time)
        await select(mark.time)
        await load()
    }

    // MARK: Lines of processes

    func toggle(_ name: String) async {
        drawn.toggle(name)
        await load()
    }

    func show(_ figure: Figure) async {
        self.figure = figure
        await load()
    }

    /// Spikes and alerts are about CPU. An alert's name is a pattern such as
    /// `cargo*`; what it stood for then is in the history.
    private func pass(_ names: [String], at time: Date) async {
        guard !names.isEmpty else { return }
        var found: [String] = []
        for name in names {
            let matching = (try? await reader.names(name, at: time)) ?? []
            // Not a name that could be drawn unless it was one all along.
            found += matching.isEmpty && !name.contains("*") ? [name] : matching
        }
        drawn.pass(found)
        figure = .cpu
    }

    // MARK: Files

    func open(recording url: URL) async {
        do {
            try await reader.open(recording: url)
            guard let extent = try await reader.extent() else {
                throw MetronError.History(message: "“\(url.lastPathComponent)” has no records.")
            }
            (recording, recordingExtent, selection, error) = (url, extent, .nothing, nil)
            (drawn, overview) = (DrawnNames(), nil)
            await showAll()
            await loadOverview()
        } catch {
            // Keep showing what was there.
            if let recording { try? await reader.open(recording: recording) } else { await reader.open(folder: folder) }
            self.error = "Can't open “\(url.lastPathComponent)”: \(Self.text(error))"
        }
    }

    func closeRecording() async {
        await reader.open(folder: folder)
        (recording, recordingExtent, selection, error) = (nil, nil, .nothing, nil)
        (drawn, overview) = (DrawnNames(), nil)
        await go(TimelineRange(.hour, endingAt: now))
        await loadOverview()
    }

    func dismissError() { error = nil }

    // MARK: Loading

    /// A point of the strip is wide, so it is read again only now and then.
    private var overviewIsOld: Bool {
        guard let span = overview?.span else { return !isEmpty }
        guard recording == nil else { return false }
        let length = span.upperBound.timeIntervalSince(span.lowerBound)
        return now.timeIntervalSince(span.upperBound) > min(max(length / 200, 30), 300)
    }

    /// Without it there is no strip, and everything else still works.
    func loadOverview() async {
        let asked = recording
        guard let extent = try? await reader.extent() else { return overview = nil }
        var span = extent
        if asked == nil {
            // At least an hour, at most a week, always up to now.
            let from = max(extent.lowerBound, now.addingTimeInterval(-TimelineRange.Span.week.seconds))
            span = min(from, now.addingTimeInterval(-TimelineRange.Span.hour.seconds))...now
        }
        guard let view = try? await reader.overview(span), asked == recording else { return }
        overview = Overview(span: span, view: view)
    }

    private func load() async {
        question += 1
        let (asked, range, figure) = (question, range, figure)
        do {
            let (graph, lines) = try await reader.view(range, names: drawn.names, figure: figure)
            guard asked == question else { return }
            if graph.points.isEmpty, recording == nil {
                let extent = try await reader.extent()
                guard asked == question else { return }
                isEmpty = extent == nil
            } else {
                isEmpty = false
            }
            (self.graph, shownRange, self.lines) = (graph, range, Lines(figure: figure, all: lines))
        } catch {
            guard asked == question else { return }
            self.error = Self.text(error)
        }
        // A selected moment doesn't change; totals of "everything" do.
        if selection == .nothing || moment == nil && totals == nil { await loadSelection() }
    }

    private func loadSelection() async {
        selectionQuestion += 1
        let (asked, selection) = (selectionQuestion, selection)
        do {
            switch selection {
            case .nothing:
                let all = range.selection(range.from, range.to)
                let totals = try await reader.totals(all)
                guard asked == selectionQuestion else { return }
                (self.totals, totalsRange, moment) = (totals, all, nil)
            case let .range(part):
                let totals = try await reader.totals(part)
                guard asked == selectionQuestion else { return }
                (self.totals, totalsRange, moment) = (totals, part, nil)
            case let .moment(time):
                let moment = try await reader.moment(time)
                guard asked == selectionQuestion else { return }
                (self.moment, totals, totalsRange) = (moment, nil, nil)
            }
        } catch {
            self.error = Self.text(error)
        }
    }

    private static func text(_ error: any Error) -> String {
        switch error {
        case let MetronError.History(message): message
        default: error.localizedDescription
        }
    }
}
