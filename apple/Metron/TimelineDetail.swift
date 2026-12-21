import MetronKit
import SwiftUI

/// Under the graph: one moment, or totals per process name.
struct TimelineDetail: View {
    let model: TimelineModel
    @State private var order = TotalsTable.byCpuTime

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            header
                .padding(.horizontal, 12)
                .padding(.vertical, 7)
            Divider()
            content.frame(maxWidth: .infinity, maxHeight: .infinity)
        }
        .onChange(of: model.figure, initial: true) { _, figure in order = TotalsTable.by(figure) }
    }

    private var drawing: TotalsTable.Drawing {
        TotalsTable.Drawing(drawn: model.drawn) { name in Task { await model.toggle(name) } }
    }

    @ViewBuilder private var header: some View {
        HStack(spacing: 8) {
            switch model.selection {
            case let .moment(time):
                Button("Previous", systemImage: "chevron.left") { Task { await model.step(forward: false) } }
                    .labelStyle(.iconOnly)
                    .help("The record before (←)")
                Button("Next", systemImage: "chevron.right") { Task { await model.step(forward: true) } }
                    .labelStyle(.iconOnly)
                    .help("The record after (→)")
                let shown = model.moment.map { Date(ms: $0.timeMs) } ?? time
                Text(TimelineRange.label(shown, seconds: model.moment?.isMinute != true, now: model.now))
                    .fontWeight(.semibold)
                    .monospacedDigit()
                if model.moment?.isMinute == true {
                    Text("average of this minute; the 2-second records are already deleted")
                        .foregroundStyle(.secondary)
                }
                Spacer()
                clear
            case let .range(part):
                Text(TimelineRange.label(part.lowerBound, part.upperBound, now: model.now)).fontWeight(.semibold)
                note
                Spacer()
                Button("Zoom to Selection") { Task { await model.zoomToSelection() } }
                clear
            case .nothing:
                Text("Totals for the whole graph").fontWeight(.semibold)
                note
                Spacer()
            }
        }
        .lineLimit(1)
    }

    private var clear: some View {
        Button("Clear") { Task { await model.clearSelection() } }
            .help("Back to the totals for the whole graph (Esc)")
    }

    /// "58 m 12 s recorded · busiest processes only".
    @ViewBuilder private var note: some View {
        if let totals = model.totals, totals.coveredMs > 0 {
            let recorded = "\(duration(Double(totals.coveredMs) / 1000)) recorded"
            let source = model.recording == nil ? "partly from the busiest processes only" : "busiest processes only"
            Text(totals.partial ? "\(recorded) · \(source)" : recorded)
                .foregroundStyle(.secondary)
                .help(totals.partial
                    ? "A minute the recorder didn't finish, and every CSV recording, only list the busiest processes of each record."
                    : "")
        }
    }

    @ViewBuilder private var content: some View {
        if case .moment = model.selection {
            if let moment = model.moment {
                MomentView(moment: moment, tiers: model.graph?.tiers ?? [], drawing: drawing)
            } else {
                ContentUnavailableView("Nothing was recorded then", systemImage: "moon.zzz")
            }
        } else {
            let long = model.totalsRange.map { $0.upperBound.timeIntervalSince($0.lowerBound) > 86_400 } ?? false
            TotalsTable(
                rows: model.totals?.rows ?? [], order: $order, selection: .constant([]), drawing: drawing, showsDay: long
            )
        }
    }
}

private struct MomentView: View {
    let moment: HistoryMoment
    let tiers: [String]
    let drawing: TotalsTable.Drawing

    var body: some View {
        HStack(alignment: .top, spacing: 0) {
            ScrollView {
                Grid(alignment: .leadingFirstTextBaseline, horizontalSpacing: 12, verticalSpacing: 4) {
                    figure("CPU", Format.percent(moment.cpuPct))
                    ForEach(Array(moment.tiers.enumerated()), id: \.offset) { i, tier in
                        figure(i < tiers.count ? tiers[i] : "Tier \(i + 1)", text(tier), color: TierStyle.color(i))
                    }
                    if let w = moment.chipW { figure("Chip power", Format.watts(w)) }
                    if let w = moment.cpuW {
                        figure("CPU power", Format.watts(w) + (moment.cpuWEstimated ? " (estimated)" : ""))
                    }
                    if let w = moment.systemW { figure("System power", Format.watts(w)) }
                    if let gpu = moment.gpuPct { figure("GPU", Format.percent(gpu)) }
                    if let c = moment.cpuC { figure("CPU temperature", "\(Int(c.rounded())) °C") }
                    if let rpm = moment.fanRpm { figure("Fan", "\(rpm) rpm") }
                    if let used = moment.memoryUsedMib { figure("Memory used", Format.gigabytes(used << 20)) }
                    if let p = moment.pressurePct { figure("Memory pressure", Format.percent(p)) }
                    if let thermal = moment.thermal { figure("Thermal state", thermal) }
                }
                .padding(12)
                .frame(maxWidth: .infinity, alignment: .leading)
            }
            .frame(width: 360)
            Divider()
            VStack(alignment: .leading, spacing: 0) {
                if !moment.events.isEmpty {
                    MomentEvents(events: moment.events)
                    Divider()
                }
                processes
            }
        }
    }

    private func text(_ tier: MomentTier) -> String {
        var parts = [Format.percent(tier.loadPct)]
        if let mhz = tier.freqMhz { parts.append(Format.ghz(mhz)) }
        if let capacity = tier.capacityPct { parts.append("\(Format.percent(capacity)) of capacity") }
        return parts.joined(separator: " · ")
    }

    private func figure(_ name: String, _ value: String, color: Color? = nil) -> some View {
        GridRow {
            HStack(spacing: 5) {
                if let color { Circle().fill(color).frame(width: 7, height: 7) }
                Text(name).foregroundStyle(.secondary)
            }
            Text(value).monospacedDigit()
        }
    }

    @ViewBuilder private var processes: some View {
        let rows = moment.processes.enumerated().map { Row(id: $0, process: $1) }
        let split = tiers.count == 2 ? tiers.first : nil
        Table(rows) {
            TableColumn("Process") { row in
                let name = row.process.name
                DrawnName(name: name, slot: drawing.drawn.slot(name)) { drawing.toggle(name) }
            }
                .width(min: 120, ideal: 190)
            TableColumn("PID") { trailing($0.process.pid.map { String($0) }) }.width(min: 40, ideal: 56)
            TableColumn("CPU %") { trailing(ProcessFormat.percent($0.process.cpuPct)) }.width(min: 50, ideal: 60)
            TableColumn(split.map { "On \($0)" } ?? "Fastest tier") {
                trailing($0.process.topTierCpuPct.map(ProcessFormat.percent))
            }
            .width(min: 60, ideal: 74)
            TableColumn("Memory") { trailing($0.process.memoryMib.map { ProcessFormat.bytes($0 << 20) }) }
                .width(min: 60, ideal: 76)
            TableColumn("QoS") { Text($0.process.qos?.name ?? "") }.width(min: 70, ideal: 110)
        }
        .overlay {
            if rows.isEmpty {
                Text("No process used at least 0.5% CPU, or none were recorded")
                    .foregroundStyle(.secondary)
            }
        }
    }

    private func trailing(_ text: String?) -> some View {
        Text(text ?? "").monospacedDigit().frame(maxWidth: .infinity, alignment: .trailing)
    }

    private struct Row: Identifiable {
        let id: Int
        let process: MomentProcess
    }
}

private struct MomentEvents: View {
    let events: [MetronEvent]

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 2) {
                ForEach(Array(events.enumerated()), id: \.offset) { _, e in
                    HStack(spacing: 6) {
                        Text(e.name).fontWeight(.medium)
                        Text(e.detail).foregroundStyle(.secondary)
                    }
                    .font(.callout)
                    .lineLimit(1)
                }
            }
            .padding(.horizontal, 12)
            .padding(.vertical, 6)
            .frame(maxWidth: .infinity, alignment: .leading)
        }
        .frame(height: min(CGFloat(events.count) * 19 + 12, 88))
    }
}
