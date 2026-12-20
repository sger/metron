import MetronKit
import SwiftUI

/// The window. Each section reads only the model properties it shows, so a
/// tick re-evaluates the core grid, the process grid and the status bar, but
/// not the toolbar or the search field.
struct ContentView: View {
    @Bindable var model: MetronModel

    var body: some View {
        VStack(spacing: 0) {
            VSplitView {
                CoreSection(model: model)
                    .frame(minHeight: 190, idealHeight: 230, maxHeight: 320)
                ProcessSection(model: model)
                    .frame(minHeight: 200, maxHeight: .infinity)
            }
            Divider()
            StatusSection(model: model)
        }
        .navigationSubtitle(model.topology?.chip ?? "")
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
        }
        .searchable(text: $model.query.filter, placement: .toolbar, prompt: "Name, user or PID")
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
            onSort: { column, ascending in
                model.query.sort = column
                model.query.ascending = ascending
            },
            onSelect: { model.selectedPid = $0 }
        )
    }
}

private struct StatusSection: View {
    let model: MetronModel

    var body: some View {
        StatusBarView(
            snapshot: model.snapshot,
            shown: model.snapshot == nil ? nil : model.arrangement.matchedCount,
            error: model.error
        )
    }
}
