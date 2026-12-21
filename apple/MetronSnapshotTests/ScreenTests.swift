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
            filtering: false, sort: model.query.sort, ascending: model.query.ascending,
            selectedPid: model.selectedPid, topTier: "Super", fresh: model.freshPids,
            history: { model.processHistory.points(for: ProcessKey($0)) }, canSplitByTier: true,
            onSort: { _, _ in }, onSelect: { _ in }, onTogglePin: { _ in }, onActivate: { _ in }
        )
    }

    @Test(arguments: Look.allCases) func gridTree(_ look: Look) {
        expectPicture(grid(Fixture.model(pinned: [])), "grid-tree", look, width: 1520, height: 340)
    }

    /// New, exited, pinned, restricted, stopped and zombie rows.
    @Test(arguments: Look.allCases) func gridFlat(_ look: Look) {
        expectPicture(grid(Fixture.model(layout: .flat)), "grid-flat", look, width: 1520, height: 340)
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
