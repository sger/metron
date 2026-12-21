import MetronKit
import SwiftUI
import Synchronization
import Testing

/// One picture per screen and state, all from `Fixture`. Record them with
/// `scripts/snapshot-tests.sh --record`.
@Suite(
    .serialized,
    .enabled(
        if: Recorded.isThisMacOS,
        "The pictures are from macOS \(Recorded.version); this is \(Recorded.current)"
    )
)
@MainActor struct ScreenTests {
    // MARK: Window

    @Test(arguments: Look.allCases) func window(_ look: Look) {
        expectPicture(ContentView(model: Fixture.model()), "window", look, width: 1280, height: 720)
    }

    /// At its smallest the window must not cut anything off at its left.
    @Test func windowAtMinimumSize() {
        expectPicture(ContentView(model: Fixture.model()), "window-minimum", .light, width: 900, height: 640)
    }

    /// The room that is left next to an open inspector.
    @Test func windowNextToInspector() {
        expectPicture(ContentView(model: Fixture.model()), "window-beside-inspector", .light, width: 620, height: 640)
    }

    // MARK: Tiles

    /// Five minutes, with the last second as `snapshot`.
    private func history(_ snapshot: Snapshot, _ power: Fixture.Power = .measured) -> SystemHistory {
        var history = SystemHistory()
        for second in 0..<Fixture.ticks - 1 {
            var tick = Fixture.snapshot(second: second, power: power, battery: snapshot.battery)
            tick.battery?.chargePct += Double(Fixture.ticks - second) / 60
            history.append(tick, pinned: [])
        }
        history.append(snapshot, pinned: [])
        return history
    }

    private func tiles(_ power: Fixture.Power = .measured, _ snapshot: Snapshot? = nil, hidden: Set<TileKind> = []) -> some View {
        let snapshot = snapshot ?? Fixture.snapshot(power: power)
        return TilesRow(snapshot: snapshot, history: history(snapshot, power), hidden: hidden).padding(10)
    }

    /// On a MacBook, with a charger that is too weak and a drive that fails.
    @Test func tilesWithWarnings() {
        let troubled = Fixture.snapshot(battery: Fixture.weakCharger, driveFails: true)
        expectPicture(tiles(.measured, troubled), "tiles-warnings", .light, width: 1000, height: 190)
    }

    /// The least height the band can have, and tiles the user hid.
    @Test func tilesWhenLow() {
        let snapshot = Fixture.snapshot(battery: Fixture.battery)
        expectPicture(tiles(.measured, snapshot, hidden: [.cores]), "tiles-low", .light, width: 640, height: 150)
        expectPicture(tiles(.measured, hidden: [.cores, .disk, .power]), "tiles-some", .light, width: 400, height: 190)
    }

    @Test(arguments: [
        (Tile.cluster(2), "super", 330), (.cluster(0), "performance", 370), (.gpu, "gpu", 340), (.memory, "memory", 380),
        (.network, "network", 430), (.disk, "disk", 420), (.battery, "battery", 420), (.power, "power", 420),
    ]) func tileDetails(_ tile: Tile, _ name: String, _ height: Int) {
        let snapshot = Fixture.snapshot(battery: Fixture.battery)
        let details = TileDetails(tile: tile, snapshot: snapshot, history: history(snapshot)) { _ in }
        expectPicture(details, "tile-\(name)", .light, width: 278, height: CGFloat(height))
    }

    @Test func tileDetailsInDark() {
        let snapshot = Fixture.snapshot(battery: Fixture.battery, driveFails: true)
        let details = TileDetails(tile: .disk, snapshot: snapshot, history: history(snapshot)) { _ in }
        expectPicture(details, "tile-disk", .dark, width: 278, height: 420)
    }

    /// GPU per process is only read once something shows it.
    @Test func tileDetailsBeforeTheFirstReading() {
        var snapshot = Fixture.snapshot()
        snapshot.processGpu = nil
        #expect(TileSummary(.gpu, snapshot).waiting == "Reading…")
        snapshot.processGpu = UsageReading(status: .unavailable(reason: "no entry"), intervalMs: nil)
        #expect(TileSummary(.gpu, snapshot).waiting == "Unavailable: no entry")
    }

    /// VoiceOver gets the figures, not only the tile's name.
    @Test func tilesSpeak() {
        let s = Fixture.snapshot(battery: Fixture.battery)
        #expect(TileSummary.title(.cluster(0), s) == "Performance 0" && TileSummary.title(.cluster(2), s) == "Super")
        #expect(TileSummary.spoken(.battery, s).hasPrefix("64%, On battery · 2 h 41 m left, Using 8.4 W"))
        #expect(TileSummary.spoken(.memory, s).contains("RAM 31.0 GB of 48.0 GB"))
    }

    @Test(arguments: Look.allCases) func tiles(_ look: Look) {
        expectPicture(tiles(), "tiles", look, width: 880, height: 190)
    }

    @Test func tilesWithEstimatedPower() {
        expectPicture(tiles(.estimated), "tiles-power-estimated", .light, width: 880, height: 190)
    }

    @Test func tilesWithStuckPower() {
        expectPicture(tiles(.stuck), "tiles-power-stuck", .light, width: 880, height: 190)
    }

    @Test func tilesWithoutPower() {
        expectPicture(tiles(.unavailable), "tiles-power-unavailable", .light, width: 880, height: 190)
    }

    // MARK: Graph

    @Test(arguments: Look.allCases) func graph(_ look: Look) {
        let model = Fixture.model()
        let graph = HistoryGraph(
            history: model.systemHistory, pinned: model.query.pinned,
            events: Fixture.events, recordings: Fixture.recordingSpans
        )
        expectPicture(graph.padding(10), "graph", look, width: 640, height: 220)
    }

    /// Under the pointer: what happened that second, and the alert there.
    @Test(arguments: Look.allCases) func graphHover(_ look: Look) {
        let model = Fixture.model()
        let graph = HistoryGraph(
            history: model.systemHistory, pinned: [], events: Fixture.events, recordings: [],
            openMoment: { _, _ in }, pointer: 396
        )
        expectPicture(graph.padding(10), "graph-hover", look, width: 640, height: 220)
    }

    // MARK: Grid

    private func grid(_ model: MetronModel) -> some View {
        ProcessGridView(
            arrangement: model.arrangement, version: model.arrangementVersion, layout: model.query.layout,
            sort: model.query.sort, ascending: model.query.ascending,
            selectedPid: model.selectedPid, topTier: "Super", highlights: true, fresh: model.freshPids,
            shades: model.shadesCells,
            columnTotals: model.columnTotals,
            history: { model.processHistory.points(for: $0.map(ProcessKey.init)) }, canSplitByTier: true,
            onSort: { _, _ in }, onSelect: { _ in }, onTogglePin: { _ in }, onActivate: { _ in },
            collapsed: model.collapsed
        )
    }

    @Test(arguments: Look.allCases) func gridTree(_ look: Look) {
        expectPicture(grid(Fixture.model(pinned: [])), "grid-tree", look, width: 1520, height: 340)
    }

    /// New, exited, pinned, restricted, stopped and zombie rows.
    @Test(arguments: Look.allCases) func gridFlat(_ look: Look) {
        expectPicture(grid(Fixture.model(layout: .flat)), "grid-flat", look, width: 1520, height: 340)
    }

    /// Totals per app; the selected process's app is open.
    @Test(arguments: Look.allCases) func gridApps(_ look: Look) {
        let model = Fixture.model(inspecting: Fixture.renderer, pinned: [], layout: .apps)
        expectPicture(grid(model), "grid-apps", look, width: 1000, height: 220)
    }

    /// A closed parent shows the totals of what is below it.
    @Test func gridClosed() {
        let model = Fixture.model(pinned: [], closed: [3305])
        expectPicture(grid(model), "grid-closed", .light, width: 1000, height: 340)
    }

    /// A paused process, pinned so that it stands first.
    @Test(arguments: Look.allCases) func gridPaused(_ look: Look) {
        let model = Fixture.model(pinned: ["paused-job"], layout: .flat)
        expectPicture(grid(model), "grid-paused", look, width: 1000, height: 130)
    }

    /// The arrow stands beside the name and doesn't move it.
    @Test(arguments: Look.allCases) func gridSorted(_ look: Look) {
        let model = Fixture.model(inspecting: nil, pinned: [], layout: .flat)
        (model.query.sort, model.query.ascending) = (.footprint, false)
        expectPicture(grid(model), "grid-sorted", look, width: 1000, height: 220)
    }

    /// Name shrank with the window, and the narrow column was saved.
    @Test func nameStaysReadableAfterReopening() throws {
        forgetSavedState()
        defer { forgetSavedState() }
        let model = Fixture.model(layout: .flat)
        /// Opens the grid at each width in turn; Name's width at the end.
        func open(_ widths: [CGFloat], then change: (NSTableColumn) -> Void = { _ in }) throws -> CGFloat {
            let host = NSHostingView(rootView: grid(model))
            let window = NSWindow(contentRect: .zero, styleMask: .borderless, backing: .buffered, defer: false)
            window.isReleasedWhenClosed = false
            window.contentView = host
            defer { window.contentView = nil; window.close() }
            for width in widths {
                window.setContentSize(NSSize(width: width, height: 340))
                host.layoutSubtreeIfNeeded()
                RunLoop.main.run(until: Date(timeIntervalSinceNow: 0.05))
            }
            func outline(in view: NSView) -> NSOutlineView? {
                view as? NSOutlineView ?? view.subviews.lazy.compactMap(outline).first
            }
            let name = try #require(outline(in: host)?.outlineTableColumn)
            let width = name.width
            change(name)
            return width
        }

        let first = try open([1520])
        #expect(first >= 240)
        #expect(try open([1520, 700, 1520, 500]) == 240 + CellMetrics.gap)
        // What 0.1.0 and earlier builds of 0.2.0 left behind.
        #expect(try open([1520]) { $0.minWidth = 36; $0.width = 72 } == first)
        let saved = UserDefaults.standard.dictionaryRepresentation().filter { $0.key.contains("ProcessGrid.v3") }
        #expect(!saved.isEmpty)
        #expect(try open([1520]) == first)
    }

    // MARK: Inspector

    @Test(arguments: Look.allCases) func inspector(_ look: Look) {
        let model = Fixture.model(inspecting: Fixture.renderer)
        let signature = Signature(
            signer: .developer("Orbit Software Ltd. (AB12CD34EF)"), identifier: "com.example.orbit.helper",
            hardenedRuntime: true, isSandboxed: true
        )
        let view = InspectorView(model: model)
            .environment(\.knownSignatures, [model.inspected?.path ?? "": signature])
        expectPicture(view, "inspector", look, width: 320, height: 1200)
    }

    @Test(arguments: Look.allCases) func inspectorExited(_ look: Look) {
        let model = Fixture.model(inspecting: Fixture.compiler, pinned: [], exits: [Fixture.compiler])
        expectPicture(InspectorView(model: model), "inspector-exited", look, width: 320, height: 860)
    }

    @Test func inspectorOfAnApp() {
        let model = Fixture.model(inspecting: Fixture.quill, pinned: [], layout: .apps)
        expectPicture(InspectorView(model: model), "inspector-app", .light, width: 320, height: 860)
    }

    @Test func inspectorCommandLine() {
        let text = ProcessFormat.commandLine(["build", "--jobs=12", "--message", "a made-up command", "/src/quill/main.c"])
        let view = CommandLineSection(read: { nil }, text: text)
        expectPicture(view.padding(), "inspector-command-line", .light, width: 320, height: 90)
    }

    nonisolated private static let openFiles = OpenFiles(
        files: [
            OpenFile(path: "/Users/alex/Library/Caches/Orbit/index", kind: .file, writable: true, deleted: false),
            OpenFile(path: "/Users/alex/Library/Caches/Orbit/old.tmp", kind: .file, writable: true, deleted: true),
            OpenFile(path: "/Users/alex/Projects/quill", kind: .workingFolder, writable: false, deleted: false),
            OpenFile(path: "/Users/alex/Projects/quill/a-file-with-a-very-long-name-that-does-not-fit.swift", kind: .file, writable: false, deleted: false),
            OpenFile(path: "/Volumes/Backup", kind: .folder, writable: false, deleted: false),
            OpenFile(path: "/dev/null", kind: .device, writable: true, deleted: false),
        ],
        sockets: 12, pipes: 3, others: 2
    )

    @Test(arguments: Look.allCases) func inspectorOpenFiles(_ look: Look) {
        let view = OpenFilesSection(read: { nil }, open: Self.openFiles)
        expectPicture(view.padding(), "inspector-open-files", look, width: 320, height: 300)
    }

    @Test func inspectorOpenFilesWhileSearching() {
        let found = OpenFilesSection(read: { nil }, open: Self.openFiles, search: "alex cache")
        let none = OpenFilesSection(read: { nil }, open: Self.openFiles, search: "nothing")
        let views = VStack(alignment: .leading, spacing: 20) { found; none }
        expectPicture(views.padding(), "inspector-open-files-search", .light, width: 320, height: 270)
    }

    /// Paths are private: nothing reads them until the user asks.
    @Test func openFilesAreReadOnDemandOnly() async {
        let reads = Mutex(0)
        let section = OpenFilesSection(read: { reads.withLock { $0 += 1 }; return Self.openFiles })
        let window = OffscreenWindow(section.padding(), width: 320, height: 60)
        #expect(reads.withLock { $0 } == 0)
        window.click(x: 285, y: 30)
        for _ in 0..<100 where reads.withLock({ $0 }) == 0 { try? await Task.sleep(for: .milliseconds(10)) }
        #expect(reads.withLock { $0 } == 1)
    }

    @Test(arguments: Look.allCases) func signatures(_ look: Look) {
        let all: [(Signature, SignatureSection.Check?)] = [
            (Signature(signer: .apple, identifier: "com.apple.ls"), .fine),
            (Signature(signer: .appStore(team: "AB12CD34EF"), identifier: "com.example.notes", hardenedRuntime: true, isSandboxed: true), .running),
            (Signature(signer: .unknown, identifier: "build", hardenedRuntime: false), .problem("a sealed resource is missing or invalid")),
            (Signature(signer: .unverified("Apple Inc."), identifier: "com.example.fake", hardenedRuntime: false), nil),
            (Signature(signer: .unsigned), nil),
        ]
        let known = Dictionary(uniqueKeysWithValues: all.enumerated().map { ("/made-up/\($0)", $1.0) })
        let views = VStack(alignment: .leading, spacing: 18) {
            ForEach(all.indices, id: \.self) { SignatureSection(path: "/made-up/\($0)", check: all[$0].1) }
        }
        expectPicture(views.padding().environment(\.knownSignatures, known), "inspector-signatures", look, width: 320, height: 860)
    }

    /// Arguments can hold passwords: nothing reads them until the user asks.
    @Test func theCommandLineIsReadOnDemandOnly() async {
        let reads = Mutex(0)
        let section = CommandLineSection(read: { reads.withLock { $0 += 1 }; return ["build"] })
        let window = OffscreenWindow(section.padding(), width: 320, height: 60)
        #expect(reads.withLock { $0 } == 0)
        window.click(x: 285, y: 30)
        for _ in 0..<100 where reads.withLock({ $0 }) == 0 { try? await Task.sleep(for: .milliseconds(10)) }
        #expect(reads.withLock { $0 } == 1)
    }

    @Test func inspectorRestricted() {
        let model = Fixture.model(inspecting: Fixture.windowServer, pinned: [])
        expectPicture(InspectorView(model: model), "inspector-restricted", .light, width: 320, height: 860)
    }

    // MARK: Status bar

    private func statusBar(tiers: Bool = false, recording: RecordingStatus? = nil, power: Fixture.Power = .measured) -> some View {
        var own = Fixture.snapshot().processes.first { $0.name == "Quill" }!
        own.cpuAvgPct = 3.8
        own.footprintBytes = 215 << 20
        return StatusBarView(
            snapshot: Fixture.snapshot(power: power), showTiers: tiers, own: own, shown: 9,
            busiest: BusyName(name: "compiler", count: 1, cpuPct: 310, pid: Fixture.compiler),
            thermal: recording == nil ? .nominal : .serious, recording: recording,
            recordingError: nil, error: nil
        )
    }

    /// The figures scroll; who is busy stays in view.
    @Test func statusBarWhenNarrow() {
        let bar = StatusBarView(
            snapshot: Fixture.snapshot(), showTiers: true, own: nil, shown: 9,
            busiest: BusyName(name: "a-process-with-a-very-long-name-indeed", count: 1, cpuPct: 910, pid: 1),
            thermal: .nominal, recording: nil, recordingError: nil, error: nil
        )
        expectPicture(bar, "status-bar-narrow", .light, width: 700, height: 28)
    }

    @Test(arguments: Look.allCases) func statusBar(_ look: Look) {
        expectPicture(statusBar(), "status-bar", look, width: 1280, height: 28)
    }

    @Test(arguments: Look.allCases) func statusBarRecording(_ look: Look) {
        let bar = statusBar(tiers: true, recording: Fixture.recording)
        expectPicture(bar, "status-bar-recording", look, width: 1600, height: 28)
    }

    @Test(arguments: Look.allCases) func statusBarPaused(_ look: Look) {
        func bar(_ paused: [String]) -> some View {
            StatusBarView(
                snapshot: Fixture.snapshot(), showTiers: false, own: nil, shown: 9,
                busiest: BusyName(name: "compiler", count: 1, cpuPct: 310, pid: Fixture.compiler), paused: paused,
                thermal: .nominal, recording: nil, recordingError: nil, error: nil
            )
        }
        let both = VStack(spacing: 0) {
            bar(["Orbit"])
            bar(["Orbit", "paused-job"])
        }
        expectPicture(both, "status-bar-paused", look, width: 1000, height: 60)
    }

    @Test func statusBarWithoutPower() {
        expectPicture(statusBar(power: .unavailable), "status-bar-power-unavailable", .light, width: 1280, height: 28)
    }

    @Test func statusBarWhileSearching() {
        let model = Fixture.model()
        model.query.filter = "app:quill cpu:>1"
        let bar = StatusBarView(
            snapshot: model.snapshot, showTiers: false, own: nil, shown: model.arrangement.matchedCount,
            matched: model.arrangement.matched, thermal: .nominal, recording: nil, recordingError: nil, error: nil
        )
        expectPicture(bar, "status-bar-search", .light, width: 1280, height: 28)
    }

    // MARK: Quit

    @Test(arguments: [(false, "quit"), (true, "force-quit")]) func quitting(_ force: Bool, _ name: String) {
        let helpers = (1...3).map { ProcessActions.Helper(pid: 2101 + $0, startTimeMs: 1) }
        let target = ProcessActions.Target(
            pid: 2101, startTimeMs: 1, name: "Orbit", isApp: true, helpers: helpers
        )
        let alert = ProcessActions.confirmation(target, force: force)
        alert.icon = NSImage(size: NSSize(width: 64, height: 64)) // there is no app here
        alert.layout()
        expectPicture(of: alert.window.contentView!, "confirm-" + name, .light)
    }

    // MARK: Events, Insights, Settings

    @Test(arguments: Look.allCases) func events(_ look: Look) {
        let log = EventLogView(entries: Fixture.events.entries.reversed()) { _ in }
        expectPicture(log, "events", look, width: 640, height: 200)
    }

    @Test func eventsEmpty() {
        expectPicture(EventLogView(entries: []) { _ in }, "events-empty", .light, width: 640, height: 120)
    }

    @Test(arguments: Look.allCases) func insights(_ look: Look) {
        expectPicture(InsightsView(model: Fixture.model()), "insights", look, width: 760, height: 460)
    }

    @Test func insightsEmpty() {
        let model = MetronModel(thermal: .nominal)
        expectPicture(InsightsView(model: model), "insights-empty", .light, width: 760, height: 300)
    }

    // MARK: Menu bar

    private let recorderOn = AgentStatus(state: .recording, installed: true, programExists: true, history: "/history")

    @Test(arguments: Look.allCases) func menuBarPanel(_ look: Look) {
        func ago(_ minutes: Double) -> Date { Fixture.now.addingTimeInterval(-60 * minutes) }
        let recent = [
            MetronEvent(time: ago(1), kind: .spike, name: "syncd", detail: "140% CPU"),
            MetronEvent(time: ago(12), kind: .alert, name: "compiler", detail: "≥ 400% CPU for 30 s"),
            MetronEvent(time: ago(47), kind: .spike, name: "Orbit Helper (Renderer) with a long name", detail: "95% CPU"),
        ]
        let panel = MenuBarPanelContent(snapshot: Fixture.snapshot(), recent: recent, recorder: recorderOn)
        expectPicture(panel, "menu-bar-panel", look, width: 290, height: 390)
    }

    @Test func menuBarPanelQuiet() {
        let panel = MenuBarPanelContent(snapshot: Fixture.snapshot(power: .unavailable), recent: [], recorder: nil)
        expectPicture(panel, "menu-bar-panel-quiet", .light, width: 290, height: 310)
    }

    @Test(arguments: Look.allCases) func menuBarIcons(_ look: Look) {
        let icons = HStack(spacing: 16) {
            ForEach([nil, .spike, .alert] as [MenuBarActivity.Attention?], id: \.self) {
                Image(nsImage: MenuBarLabel.icon($0))
            }
        }
        expectPicture(icons, "menu-bar-icons", look, width: 110, height: 30)
    }

    @Test func settingsGeneral() {
        expectPicture(GeneralSettings(), "settings-general", .light, width: 620, height: 360)
    }

    // MARK: Timeline

    private func timeline(_ prepare: (TimelineModel) async -> Void = { _ in }) async -> TimelineScreen {
        let model = TimelineModel(folder: HistoryFixture.folder, clock: { Fixture.now })
        await model.goToNow()
        await prepare(model)
        await model.loadOverview()
        return TimelineScreen(model: model)
    }

    /// The last hour, with a gap, a spike and an alert.
    @Test(arguments: Look.allCases) func timeline(_ look: Look) async {
        expectPicture(await timeline(), "timeline", look, width: 1040, height: 640)
    }

    /// The spike's own record.
    @Test(arguments: Look.allCases) func timelineMoment(_ look: Look) async {
        let view = await timeline { await $0.select(HistoryFixture.spike) }
        expectPicture(view, "timeline-moment", look, width: 1040, height: 640)
    }

    @Test func timelineMomentInGap() async {
        let view = await timeline { await $0.select(HistoryFixture.gap) }
        expectPicture(view, "timeline-moment-gap", .light, width: 1040, height: 640)
    }

    @Test func timelineRange() async {
        let view = await timeline {
            await $0.select(Fixture.now.addingTimeInterval(-26 * 60)...Fixture.now.addingTimeInterval(-15 * 60))
        }
        expectPicture(view, "timeline-range", .light, width: 1040, height: 640)
    }

    @Test(arguments: Look.allCases) func timelineWeek(_ look: Look) async {
        expectPicture(await timeline { await $0.show(.week) }, "timeline-week", look, width: 1040, height: 640)
    }

    /// The build and an app beside it, below the load of the whole Mac.
    @Test(arguments: Look.allCases) func timelineLines(_ look: Look) async {
        let view = await timeline {
            for name in ["compiler", "Quill Helper (Renderer)", "syncd"] { await $0.toggle(name) }
        }
        expectPicture(view, "timeline-lines", look, width: 1040, height: 640)
    }

    /// The pointer reads out every line.
    @Test func timelineLinesHover() async {
        var view = await timeline {
            for name in ["compiler", "Quill Helper (Renderer)"] { await $0.toggle(name) }
        }
        view.pointer = 620
        expectPicture(view, "timeline-lines-hover", .light, width: 1040, height: 640)
    }

    /// What a click on the alert's mark leads to: one line, with its peaks.
    @Test func timelineAlert() async {
        let view = await timeline { model in
            await model.show(.week)
            await model.open(Fixture.now.addingTimeInterval(-22 * 60), about: ["comp*"])
        }
        expectPicture(view, "timeline-alert", .light, width: 1040, height: 640)
    }

    @Test func timelineGpu() async {
        let view = await timeline {
            await $0.toggle("Quill Helper (Renderer)")
            await $0.toggle("zsh") // nothing is known about it
            await $0.show(.gpu)
        }
        expectPicture(view, "timeline-gpu", .light, width: 1040, height: 640)
    }

    /// Five names in the smallest window.
    @Test func timelineNetworkSmall() async {
        let view = await timeline {
            for name in ["syncd", "Tuner", "Quill", "Quill Helper (Renderer)", "compiler"] { await $0.toggle(name) }
            await $0.show(.network)
        }
        expectPicture(view, "timeline-network-small", .light, width: 760, height: 480)
    }

    @Test func timelineLinesSmall() async {
        let view = await timeline { await $0.toggle("compiler") }
        expectPicture(view, "timeline-lines-small", .light, width: 760, height: 480)
    }

    @Test func timelineWeekLines() async {
        let view = await timeline {
            await $0.show(.week)
            for name in ["compiler", "Quill"] { await $0.toggle(name) }
        }
        expectPicture(view, "timeline-week-lines", .light, width: 1040, height: 640)
    }

    /// Two days back only the minute is left.
    @Test func timelineOldMoment() async {
        let view = await timeline {
            await $0.show(.week)
            await $0.select(Fixture.now.addingTimeInterval(-2 * 86_400 - 1320))
        }
        expectPicture(view, "timeline-moment-old", .light, width: 1040, height: 640)
    }

    @Test func timelineRecording() async {
        let view = await timeline { await $0.open(recording: HistoryFixture.recording) }
        expectPicture(view, "timeline-recording", .light, width: 1040, height: 640)
    }

    @Test func timelineEmpty() async {
        let model = TimelineModel(folder: URL(filePath: "/nowhere"), clock: { Fixture.now })
        await model.goToNow()
        expectPicture(TimelineScreen(model: model), "timeline-empty", .light, width: 1040, height: 480)
    }

    /// The switch in it, and once it is on.
    @Test func recordingOffer() {
        let off = AgentStatus(state: .off, installed: false, history: "/history")
        let on = AgentStatus(state: .recording, installed: true, programExists: true, history: "/history")
        let offers = VStack {
            RecordingOffer(status: off) {}
            RecordingOffer(status: on) {}
            RecordingOffer(status: off, failure: "launchctl couldn't load the login item") {}
        }
        expectPicture(offers, "recording-offer", .light, width: 640, height: 720)
    }

    // MARK: First launch, Help

    @Test(arguments: Look.allCases) func welcome(_ look: Look) {
        expectPicture(WelcomeView(location: .permanent), "welcome", look, width: 520, height: 470)
    }

    @Test func welcomeProblems() {
        // On the disk image, and when turning the recorder on failed.
        expectPicture(WelcomeView(location: .temporary), "welcome-disk-image", .light, width: 520, height: 510)
        let failed = WelcomeView(
            location: .permanent, failure: "launchctl couldn't load the login item", records: true
        )
        expectPicture(failed, "welcome-failed", .light, width: 520, height: 510)
    }

    @Test(arguments: Look.allCases) func sources(_ look: Look) {
        let report = SourceReport(Fixture.snapshot(), topology: Fixture.topology)
        expectPicture(SourcesList(report: report) { "" }, "sources", look, width: 620, height: 620)
    }

    @Test func sourcesUnavailable() {
        var snapshot = Fixture.snapshot(power: .unavailable, battery: Fixture.battery)
        snapshot.processGpu = UsageReading(status: .unavailable(reason: "no GPU driver answers"), intervalMs: nil)
        snapshot.processNetwork = nil
        let report = SourceReport(snapshot, topology: Fixture.topology)
        expectPicture(SourcesList(report: report) { "" }, "sources-unavailable", .light, width: 620, height: 720)
    }

    /// The tab's content: Settings shows its tabs in the window's toolbar.
    @Test(arguments: Look.allCases) func settingsAlerts(_ look: Look) {
        let view = AlertsSettings(rules: .constant(Fixture.alertRules))
        expectPicture(view, "settings-alerts", look, width: 620, height: 320)
    }

    /// Settings › Recording in each of its states. The history starts on the
    /// fixtures' day.
    @Test(arguments: Look.allCases) func settingsRecording(_ look: Look) {
        let status = AgentStatus(
            state: .recording, installed: true, program: "/metron", programExists: true, version: "0.2.0",
            history: "/history", historyBytes: 48_300_000,
            firstRecordMs: 1_768_384_800_000, lastRecordMs: 1_768_471_200_000
        )
        expectPicture(recording(status), "settings-recording", look, width: 620, height: 360)
    }

    @Test func settingsRecordingOff() {
        let off = AgentStatus(state: .off, installed: false, history: "/history")
        expectPicture(recording(off), "settings-recording-off", .light, width: 620, height: 360)
        expectPicture(recording(off, .temporary), "settings-recording-not-installed", .light, width: 620, height: 360)
    }

    @Test func settingsRecordingProblems() {
        var status = AgentStatus(
            state: .stopped, installed: true, program: "/metron", programExists: true,
            history: "/history", historyBytes: 820_000, firstRecordMs: 1_768_384_800_000
        )
        expectPicture(recording(status), "settings-recording-stopped", .light, width: 620, height: 360)
        status.state = .waiting
        expectPicture(recording(status), "settings-recording-waiting", .light, width: 620, height: 360)
        status.state = .recording
        status.error = "can't write the history: No space left on device (os error 28)"
        expectPicture(recording(status), "settings-recording-failing", .light, width: 620, height: 360)
    }

    private func recording(_ status: AgentStatus, _ location: AppLocation = .permanent) -> some View {
        RecordingSettingsContent(
            status: status, problem: status.problem(appVersion: "0.2.0"), location: location
        )
    }
}
