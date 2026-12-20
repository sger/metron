import MetronKit
import SwiftUI

/// The window, laid out like Process Lasso: graphs and core bars on top, the
/// process grid in the middle, the event log below, the inspector on the
/// right. Each section reads only the model properties it shows, so a tick
/// re-evaluates the sections, but not the toolbar or the search field.
struct ContentView: View {
    @Bindable var model: MetronModel
    @AppStorage("showInspector") private var showInspector = true
    @AppStorage("showEvents") private var showEvents = false

    var body: some View {
        VStack(spacing: 0) {
            VSplitView {
                HSplitView {
                    ChartsSection(model: model)
                        .frame(minWidth: 260, idealWidth: 380, maxWidth: 560)
                    CoreSection(model: model)
                        .frame(minWidth: 300)
                }
                .frame(minHeight: 190, idealHeight: 230, maxHeight: 320)
                ProcessSection(model: model)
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
        .inspector(isPresented: $showInspector) {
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
                .help("All processes, or only those that used CPU in the last 60 s")
            }
            ToolbarItem {
                Picker("Layout", selection: $model.query.layout) {
                    Label("Tree", systemImage: "list.bullet.indent").tag(ProcessLayout.tree)
                    Label("Flat", systemImage: "list.bullet").tag(ProcessLayout.flat)
                }
                .pickerStyle(.segmented)
                .help("Show processes as a parent/child tree or a flat list")
            }
            ToolbarItem {
                RecordButton(model: model)
            }
            ToolbarItem {
                Toggle(isOn: $showEvents) {
                    Label("Events", systemImage: "list.bullet.rectangle")
                }
                .help("Show or hide the event log")
            }
            ToolbarItem {
                Toggle(isOn: $showInspector) {
                    Label("Inspector", systemImage: "sidebar.right")
                }
                .help("Show or hide the inspector")
            }
        }
        .searchable(text: $model.query.filter, placement: .toolbar, prompt: "Name, user or PID")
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

private struct ChartsSection: View {
    let model: MetronModel

    var body: some View {
        ChartsView(history: model.systemHistory)
            .padding([.leading, .vertical])
            .padding(.trailing, 8)
    }
}

private struct CoreSection: View {
    let model: MetronModel

    var body: some View {
        Group {
            if let snapshot = model.snapshot {
                CoreGridView(snapshot: snapshot)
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
        .padding()
    }
}

private struct ProcessSection: View {
    let model: MetronModel

    var body: some View {
        ProcessGridView(
            arrangement: model.arrangement,
            version: model.arrangementVersion,
            layout: model.query.layout,
            filtering: !model.query.filter.trimmingCharacters(in: .whitespaces).isEmpty,
            sort: model.query.sort,
            ascending: model.query.ascending,
            selectedPid: model.selectedPid,
            onSort: { column, ascending in
                model.query.sort = column
                model.query.ascending = ascending
            },
            onSelect: { model.selectedPid = $0 },
            onTogglePin: { model.togglePin($0) }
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

    var body: some View {
        StatusBarView(
            snapshot: model.snapshot,
            shown: model.snapshot == nil ? nil : model.arrangement.matchedCount,
            thermal: model.thermalState,
            recording: model.recording,
            recordingError: model.recordingError,
            error: model.error
        )
    }
}
