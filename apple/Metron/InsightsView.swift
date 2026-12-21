import MetronKit
import SwiftUI

/// Session totals per process name: CPU time, peak, spikes, starts and
/// exits since launch or the last reset.
struct InsightsView: View {
    let model: MetronModel
    @State private var order = TotalsTable.byCpuTime
    @State private var filter = ""
    @State private var selection: Set<String> = []
    @Environment(\.showInTimeline) private var showInTimeline

    var body: some View {
        let insights = model.insights
        let needle = filter.trimmingCharacters(in: .whitespaces)
        let rows = (insights?.rows ?? [])
            .filter { needle.isEmpty || $0.name.localizedCaseInsensitiveContains(needle) }

        TotalsTable(rows: rows, order: $order, selection: $selection)
        .contextMenu(forSelectionType: String.self) { names in
            Button("Show in Timeline") { showInTimeline(.processes(names.sorted())) }
                .disabled(names.isEmpty)
        }
        .searchable(text: $filter, placement: .toolbar, prompt: "Name")
        .navigationSubtitle(insights?.since.map { "since \($0.formatted(date: .omitted, time: .shortened))" } ?? "")
        .toolbar {
            ToolbarItem {
                Button("Reset", systemImage: "arrow.counterclockwise") { model.resetInsights() }
                    .help("Start counting again from now")
            }
        }
        .task { await model.openInsights() }
        .onDisappear { model.closeInsights() }
        .overlay {
            // Not while the window waits for its first totals.
            if model.snapshot == nil || insights?.rows.isEmpty == true {
                ContentUnavailableView(
                    "Collecting",
                    systemImage: "chart.bar.doc.horizontal",
                    description: Text("Totals per process name appear after the next tick.")
                )
            }
        }
    }
}

/// Totals per process name, in the Insights window and the Timeline.
struct TotalsTable: View {
    let rows: [InsightRow]
    @Binding var order: [KeyPathComparator<InsightRow>]
    @Binding var selection: Set<String>
    /// The Timeline's: a click on a name draws it.
    var drawing: Drawing?
    /// Times say their day too, for totals over more than one.
    var showsDay = false

    struct Drawing {
        let drawn: DrawnNames
        let toggle: (String) -> Void
    }

    static let byCpuTime = [KeyPathComparator(\InsightRow.cpuSeconds, order: .reverse)]
    static func by(_ figure: Figure) -> [KeyPathComparator<InsightRow>] {
        switch figure {
        case .cpu: byCpuTime
        case .gpu: [KeyPathComparator(\InsightRow.gpuSeconds, order: .reverse)]
        case .network: [KeyPathComparator(\InsightRow.networkBytes, order: .reverse)]
        }
    }

    var body: some View {
        let day: Date.FormatStyle.DateStyle = showsDay ? .abbreviated : .omitted
        Table(rows.sorted(using: order + [KeyPathComparator(\.name)]), selection: $selection, sortOrder: $order) {
            TableColumn("Name", value: \.name) { r in
                if let drawing {
                    DrawnName(name: r.name, slot: drawing.drawn.slot(r.name)) { drawing.toggle(r.name) }
                } else {
                    Text(r.name).lineLimit(1).help(r.name)
                }
            }
            .width(min: 140, ideal: 180)
            TableColumn("CPU time", value: \.cpuSeconds) { r in
                Text(ProcessFormat.cpuTime(UInt64(r.cpuSeconds * 1e9))).monospacedDigit()
                    .frame(maxWidth: .infinity, alignment: .trailing)
            }
            .width(min: 70, ideal: 90)
            TableColumn("Peak CPU %", value: \.peakCpuPct) { r in
                Text(ProcessFormat.percent(r.peakCpuPct)).monospacedDigit()
                    .frame(maxWidth: .infinity, alignment: .trailing)
                    .help(r.peakTime.map { "at \($0.formatted(date: day, time: .standard))" } ?? "")
            }
            .width(min: 70, ideal: 90)
            if drawing != nil {
                TableColumn("GPU time", value: \.gpuSeconds) { r in
                    Text(r.gpuSeconds < 0.005 ? "" : ProcessFormat.cpuTime(UInt64(r.gpuSeconds * 1e9))).monospacedDigit()
                        .frame(maxWidth: .infinity, alignment: .trailing)
                }
                .width(min: 60, ideal: 80)
                TableColumn("Network", value: \.networkBytes) { r in
                    Text(r.networkBytes == 0 ? "" : ProcessFormat.bytes(r.networkBytes)).monospacedDigit()
                        .frame(maxWidth: .infinity, alignment: .trailing)
                        .help("Received \(ProcessFormat.bytes(r.receivedBytes)), sent \(ProcessFormat.bytes(r.sentBytes))")
                }
                .width(min: 60, ideal: 80)
            }
            TableColumn("Spikes", value: \.spikes) { r in
                Text(r.spikes == 0 ? "" : "\(r.spikes)").monospacedDigit()
                    .frame(maxWidth: .infinity, alignment: .trailing)
            }
            .width(min: 50, ideal: 60)
            TableColumn("Last spike", value: \.lastSpikeOrder) { r in
                Text(r.lastSpike.map(spikeTime) ?? "").monospacedDigit()
            }
            .width(min: 70, ideal: showsDay ? 120 : 90)
            TableColumn("Starts", value: \.starts) { r in
                Text(r.starts == 0 ? "" : "\(r.starts)").monospacedDigit()
                    .frame(maxWidth: .infinity, alignment: .trailing)
            }
            .width(min: 50, ideal: 60)
            TableColumn("Exits", value: \.exits) { r in
                Text(r.exits == 0 ? "" : "\(r.exits)").monospacedDigit()
                    .frame(maxWidth: .infinity, alignment: .trailing)
            }
            .width(min: 50, ideal: 60)
        }
    }

    private func spikeTime(_ time: Date) -> String {
        showsDay
            ? time.formatted(.dateTime.month(.abbreviated).day().hour().minute())
            : time.formatted(date: .omitted, time: .standard)
    }
}

extension InsightRow {
    /// For sorting by last spike; rows without one sort as oldest.
    var lastSpikeOrder: Double { lastSpike?.timeIntervalSince1970 ?? 0 }
    var networkBytes: UInt64 { receivedBytes + sentBytes }
}

/// A name in the Timeline's tables, with a dot in its line's colour. A click
/// draws it or takes it away.
struct DrawnName: View {
    let name: String
    /// Its colour; nil when it isn't drawn.
    let slot: Int?
    let toggle: () -> Void

    var body: some View {
        Button(action: toggle) {
            HStack(spacing: 6) {
                Circle()
                    .strokeBorder(slot.map(LineStyle.color) ?? Color.secondary.opacity(0.5), lineWidth: slot == nil ? 1 : 4)
                    .frame(width: 8, height: 8)
                Text(name).lineLimit(1)
                Spacer(minLength: 0)
            }
            .contentShape(.rect)
        }
        .buttonStyle(.plain)
        .help(slot == nil ? "Draw “\(name)” in the graph" : "Take “\(name)” out of the graph")
        .accessibilityAddTraits(slot == nil ? [] : .isSelected)
    }
}
