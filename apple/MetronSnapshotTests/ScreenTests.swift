import MetronKit
import SwiftUI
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

    private func tiles(_ power: Fixture.Power = .measured) -> some View {
        var history = SystemHistory()
        for second in 0..<Fixture.ticks {
            history.append(Fixture.snapshot(second: second, power: power), pinned: [])
        }
        return TilesRow(snapshot: Fixture.snapshot(power: power), history: history).padding(10)
    }

    @Test(arguments: Look.allCases) func tiles(_ look: Look) {
        expectPicture(tiles(), "tiles", look, width: 760, height: 190)
    }

    @Test func tilesWithEstimatedPower() {
        expectPicture(tiles(.estimated), "tiles-power-estimated", .light, width: 760, height: 190)
    }

    @Test func tilesWithStuckPower() {
        expectPicture(tiles(.stuck), "tiles-power-stuck", .light, width: 760, height: 190)
    }

    @Test func tilesWithoutPower() {
        expectPicture(tiles(.unavailable), "tiles-power-unavailable", .light, width: 760, height: 190)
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

    // MARK: Grid

    private func grid(_ model: MetronModel) -> some View {
        ProcessGridView(
            arrangement: model.arrangement, version: model.arrangementVersion, layout: model.query.layout,
            sort: model.query.sort, ascending: model.query.ascending,
            selectedPid: model.selectedPid, topTier: "Super", highlights: true, fresh: model.freshPids,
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
        #expect(try open([1520, 700, 1520, 500]) == 240)
        // What 0.1.0 and earlier builds of 0.2.0 left behind.
        #expect(try open([1520]) { $0.minWidth = 36; $0.width = 72 } == first)
        let saved = UserDefaults.standard.dictionaryRepresentation().filter { $0.key.contains("ProcessGrid.v3") }
        #expect(!saved.isEmpty)
        #expect(try open([1520]) == first)
    }

    // MARK: Inspector

    @Test(arguments: Look.allCases) func inspector(_ look: Look) {
        let model = Fixture.model(inspecting: Fixture.renderer)
        expectPicture(InspectorView(model: model), "inspector", look, width: 320, height: 860)
    }

    @Test(arguments: Look.allCases) func inspectorExited(_ look: Look) {
        let model = Fixture.model(inspecting: Fixture.compiler, pinned: [], exits: [Fixture.compiler])
        expectPicture(InspectorView(model: model), "inspector-exited", look, width: 320, height: 860)
    }

    @Test func inspectorOfAnApp() {
        let model = Fixture.model(inspecting: Fixture.quill, pinned: [], layout: .apps)
        expectPicture(InspectorView(model: model), "inspector-app", .light, width: 320, height: 860)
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
            thermal: recording == nil ? .nominal : .serious, recording: recording,
            recordingError: nil, error: nil
        )
    }

    @Test(arguments: Look.allCases) func statusBar(_ look: Look) {
        expectPicture(statusBar(), "status-bar", look, width: 1280, height: 28)
    }

    @Test(arguments: Look.allCases) func statusBarRecording(_ look: Look) {
        let bar = statusBar(tiers: true, recording: Fixture.recording)
        expectPicture(bar, "status-bar-recording", look, width: 1600, height: 28)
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
        let target = ProcessActions.Target(pid: 2101, startTimeMs: 1, name: "Orbit", isApp: true, others: 3)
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
        expectPicture(panel, "menu-bar-panel", look, width: 290, height: 276)
    }

    @Test func menuBarPanelQuiet() {
        let panel = MenuBarPanelContent(snapshot: Fixture.snapshot(power: .unavailable), recent: [], recorder: nil)
        expectPicture(panel, "menu-bar-panel-quiet", .light, width: 290, height: 196)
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
