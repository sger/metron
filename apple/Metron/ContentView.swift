import MetronKit
import SwiftUI

/// The window: a history graph and core tiles on top, the process grid in
/// the middle, the event log below, the inspector on the right. Each section
/// reads only the model properties it shows, so a tick re-evaluates the
/// sections, but not the toolbar or the search field.
struct ContentView: View {
    @Bindable var model: MetronModel
    /// A click on the graph opens that moment in the Timeline.
    var recordsInBackground = false
    @Environment(\.openWindow) private var openWindow
    @Environment(\.showInTimeline) private var showInTimeline
    @AppStorage("showEvents") private var showEvents = false
    @AppStorage("showGraph") private var showGraph = true
    /// The inspector opens when a process is selected, unless the user
    /// closed it while one was; that lasts until they open it again.
    @State private var showInspector = false
    @State private var inspectorDismissed = false
    /// Opened by a selection (not by the user), so it closes with it too.
    @State private var inspectorAutoOpened = false
    @FocusState private var searching: Bool

    var body: some View {
        VStack(spacing: 0) {
            VSplitView {
                if showGraph {
                    OverviewSection(model: model, openMoment: recordsInBackground ? { showInTimeline(.moment($0, about: $1)) } : nil)
                        .frame(minHeight: 150, idealHeight: 190, maxHeight: 320)
                }
                ProcessSection(model: model, activate: openInspector)
                    .frame(minHeight: 200, maxHeight: .infinity)
                if showEvents {
                    EventSection(model: model)
                        .frame(minHeight: 80, idealHeight: 150, maxHeight: 400)
                }
            }
            Divider()
            StatusSection(model: model)
        }
        .navigationSubtitle(model.topology?.chip ?? "")
        .inspector(isPresented: inspectorBinding) {
            InspectorView(model: model)
                .inspectorColumnWidth(min: 260, ideal: 320, max: 480)
        }
        .toolbar {
            ToolbarItem {
                Picker("Show", selection: $model.query.scope) {
                    Text("All").tag(ProcessScope.all)
                    Text("Active").tag(ProcessScope.active)
                }
                .pickerStyle(.segmented)
                .help("All processes, or only those that used at least 0.1% of a core in the last 60 s")
            }
            ToolbarItem {
                Picker("Layout", selection: $model.query.layout) {
                    Label("Tree", systemImage: "list.bullet.indent").tag(ProcessLayout.tree)
                    Label("Apps", systemImage: "square.grid.2x2").tag(ProcessLayout.apps)
                    Label("Flat", systemImage: "list.bullet").tag(ProcessLayout.flat)
                }
                .pickerStyle(.segmented)
                .help("Show processes as a parent/child tree, one row per app, or a flat list")
            }
            ToolbarItem {
                Toggle(isOn: $model.holdsOrder) {
                    Label("Hold Order", systemImage: model.holdsOrder ? "lock.fill" : "lock.open")
                }
                .help("Keep rows where they are while their figures go on (Space)")
            }
            ToolbarItem {
                RecordButton(model: model)
            }
            ToolbarItem {
                Button {
                    openWindow(id: "timeline")
                } label: {
                    Label("Timeline", systemImage: "clock.arrow.circlepath")
                }
                .help("Look back at what was recorded in the background")
            }
            ToolbarItem {
                Button {
                    openWindow(id: "insights")
                } label: {
                    Label("Insights", systemImage: "chart.bar.doc.horizontal")
                }
                .help("CPU time, peaks, spikes, starts and exits per process name (⇧⌘I)")
            }
            ToolbarItem {
                Toggle(isOn: $showEvents) {
                    Label("Events", systemImage: "list.bullet.rectangle")
                }
                .help("Show or hide the event log")
            }
            ToolbarItem {
                Toggle(isOn: $showGraph) {
                    Label("Graph", systemImage: "chart.xyaxis.line")
                }
                .keyboardShortcut("g", modifiers: [.command, .option])
                .help("Show or hide the graph and core tiles (⌥⌘G)")
            }
            ToolbarItem {
                Toggle(isOn: inspectorBinding) {
                    Label("Inspector", systemImage: "sidebar.right")
                }
                .keyboardShortcut("i", modifiers: .command)
                .help("Show or hide the inspector (⌘I)")
            }
        }
        .searchable(text: $model.query.filter, placement: .toolbar, prompt: "Name, app or cpu:>50")
        .searchFocused($searching)
        .focusedSceneValue(\.searchField, $searching)
        // At first too: the menu-bar panel can select one before this appears.
        .onChange(of: model.selectedPid, initial: true) { _, pid in
            if pid == nil {
                if inspectorAutoOpened {
                    showInspector = false
                    inspectorAutoOpened = false
                }
            } else if !showInspector && !inspectorDismissed {
                showInspector = true
                inspectorAutoOpened = true
            }
        }
    }

    /// The inspector's visibility as the user changes it (toolbar, ⌘I or
    /// dragging it closed). Changes made for a selection bypass this.
    private var inspectorBinding: Binding<Bool> {
        Binding(
            get: { showInspector },
            set: { shown in
                showInspector = shown
                inspectorAutoOpened = false
                inspectorDismissed = !shown && model.selectedPid != nil
            }
        )
    }

    /// A double-click on a row: select it and show the inspector.
    private func openInspector(_ pid: Int32) {
        model.selectedPid = pid
        showInspector = true
        inspectorAutoOpened = false
        inspectorDismissed = false
    }
}

/// Starts or stops a recording. Reads only `isRecording`, so it isn't
/// re-evaluated every tick.
private struct RecordButton: View {
    let model: MetronModel

    var body: some View {
        Button {
            Task { await model.toggleRecording() }
        } label: {
            Label(
                model.isRecording ? "Stop Recording" : "Record",
                systemImage: model.isRecording ? "stop.circle.fill" : "record.circle"
            )
        }
        .foregroundStyle(model.isRecording ? .red : .primary)
        .help(
            model.isRecording
                ? "Stop recording and show the CSV files in Finder"
                : "Record every tick to CSV in Documents/Metron (same format as `metron record`)"
        )
    }
}

/// The history graph and, to its right, the cluster, memory and power tiles.
/// When there isn't room for both, the tiles scroll sideways: the band must
/// never be wider than the window, or everything in it is cut off.
private struct OverviewSection: View {
    @Bindable var model: MetronModel
    let openMoment: ((Date, _ about: [String]) -> Void)?

    private static let gap: CGFloat = 10
    /// The least room the graph gets while the tiles still fit.
    private static let graphWidth: CGFloat = 300

    var body: some View {
        Group {
            if let snapshot = model.snapshot {
                GeometryReader { geo in
                    let tiles = TilesRow(
                        snapshot: snapshot, history: model.systemHistory, hidden: model.hiddenTiles,
                        open: $model.openTile, select: { model.selectedPid = $0 }
                    )
                    .fixedSize(horizontal: true, vertical: false)
                    let width = TilesRow.width(for: snapshot, hidden: model.hiddenTiles)
                    let fits = geo.size.width - Self.gap - width >= Self.graphWidth
                    HStack(spacing: Self.gap) {
                        HistoryGraph(
                            history: model.systemHistory,
                            pinned: model.query.pinned,
                            events: model.eventLog,
                            recordings: model.recordingSpans,
                            openMoment: openMoment
                        )
                        .frame(width: fits ? nil : min(Self.graphWidth, geo.size.width / 2))
                        if fits { tiles } else { ScrollView(.horizontal) { tiles } }
                    }
                }
            } else if let error = model.error {
                ContentUnavailableView(
                    "Sampler failed",
                    systemImage: "exclamationmark.triangle",
                    description: Text(error)
                )
            } else {
                ProgressView("Sampling…")
                    .frame(maxWidth: .infinity, maxHeight: .infinity)
            }
        }
        .padding(.horizontal, 12)
        .padding(.vertical, 10)
    }
}

private struct ProcessSection: View {
    let model: MetronModel
    /// Double-click on a row.
    let activate: (Int32) -> Void
    @Environment(\.showInTimeline) private var showInTimeline

    var body: some View {
        ProcessGridView(
            arrangement: model.arrangement,
            version: model.arrangementVersion,
            layout: model.query.layout,
            sort: model.query.sort,
            ascending: model.query.ascending,
            selectedPid: model.selectedPid,
            topTier: model.topology?.splitTierName,
            highlights: model.highlightChanges,
            fresh: model.freshPids,
            shades: model.shadesCells,
            columnTotals: model.columnTotals,
            history: { model.processHistory.points(for: $0.map(ProcessKey.init)) },
            canSplitByTier: model.topology.map { $0.splitTierName != nil } ?? true,
            onSort: { column, ascending in
                model.query.sort = column
                model.query.ascending = ascending
            },
            onSelect: { model.selectedPid = $0 },
            onTogglePin: { model.togglePin($0) },
            onActivate: activate,
            collapsed: model.collapsed,
            onCollapse: { model.collapsed = $0 },
            onColumns: { model.shownColumns = $0 },
            onHold: { model.holdsOrder.toggle() },
            onQuit: { model.quit($0, force: $1) },
            onPause: { model.setPaused($0, $1) },
            onBackground: { model.setBackground($0, $1) },
            onTimeline: { showInTimeline(.processes(model.arrangement.historyNames($0))) }
        )
    }
}

private struct EventSection: View {
    let model: MetronModel

    var body: some View {
        // `eventCount` is observed; the log itself is not.
        let _ = model.eventCount
        EventLogView(entries: model.eventLog.entries.reversed()) { model.selectedPid = $0 }
    }
}

private struct StatusSection: View {
    let model: MetronModel
    @AppStorage("showGraph") private var showGraph = true

    var body: some View {
        StatusBarView(
            snapshot: model.snapshot,
            // The tiles already show the tiers.
            showTiers: !showGraph,
            own: model.arrangement.rows[ProcessInfo.processInfo.processIdentifier],
            shown: model.snapshot == nil ? nil : model.arrangement.matchedCount,
            matched: model.arrangement.matched,
            busiest: model.systemHistory.points.last?.busiest.first,
            select: { model.selectedPid = $0 },
            paused: model.paused.map(\.name),
            resumeAll: { model.resumeAll() },
            thermal: model.thermalState,
            recording: model.recording,
            recordingError: model.recordingError,
            error: model.error
        )
    }
}

extension FocusedValues {
    /// Whether the main window's search field has the cursor.
    @Entry var searchField: FocusState<Bool>.Binding?
}
