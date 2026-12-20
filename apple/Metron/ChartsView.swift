import Charts
import MetronKit
import SwiftUI

/// The last five minutes: CPU (total, each tier and each pinned name),
/// memory pressure and chip power. Lines only, no animation.
struct ChartsView: View {
    let history: SystemHistory

    var body: some View {
        let (data, duration) = Perf.timed("charts") { ChartData(history) }
        let _ = PerfStats.shared.record("charts", duration)
        VStack(alignment: .leading, spacing: 6) {
            Panel(title: "CPU", value: data.latest?.cpuPct.map { String(format: "%.0f%%", $0) }) {
                Chart(data.cpu) { p in
                    LineMark(x: .value("Time", p.time), y: .value("%", p.value), series: .value("Series", p.series))
                        .foregroundStyle(by: .value("Series", p.series))
                        .lineStyle(p.pinned ? StrokeStyle(lineWidth: 1.5, dash: [4, 3]) : StrokeStyle(lineWidth: 1.5))
                }
                .chartForegroundStyleScale(domain: data.cpuSeries, range: data.cpuColors)
                .chartXScale(domain: data.window)
                .chartYScale(domain: 0...data.cpuMax)
                .chartXAxis(.hidden)
                .chartYAxis { AxisMarks(position: .leading, values: .automatic(desiredCount: 3)) }
                .chartLegend(position: .top, alignment: .leading, spacing: 2)
            }
            .frame(maxHeight: .infinity)

            HStack(spacing: 12) {
                Panel(
                    title: "Memory pressure",
                    value: data.latest?.memory.map { String(format: "%.0f%%", $0) }
                ) {
                    if data.memory.isEmpty {
                        Unavailable()
                    } else {
                        Chart(data.memory) { p in
                            LineMark(x: .value("Time", p.time), y: .value("%", p.value))
                                .foregroundStyle(.purple)
                        }
                        .chartXScale(domain: data.window)
                        .chartYScale(domain: 0...100)
                        .chartXAxis(.hidden)
                        .chartYAxis { AxisMarks(position: .leading, values: [0, 50, 100]) }
                    }
                }
                Panel(title: "Chip power", value: data.latest?.chipW.map { String(format: "%.1f W", $0) }) {
                    if data.power.isEmpty {
                        Unavailable()
                    } else {
                        Chart(data.power) { p in
                            LineMark(x: .value("Time", p.time), y: .value("W", p.value))
                                .foregroundStyle(.orange)
                        }
                        .chartXScale(domain: data.window)
                        .chartXAxis(.hidden)
                        .chartYAxis { AxisMarks(position: .leading, values: .automatic(desiredCount: 3)) }
                    }
                }
            }
            .frame(height: 64)
        }
        .transaction { $0.animation = nil }
    }
}

/// A titled chart with the newest value on the right.
private struct Panel<Content: View>: View {
    let title: String
    let value: String?
    @ViewBuilder let content: Content

    var body: some View {
        VStack(alignment: .leading, spacing: 2) {
            HStack {
                Text(title).font(.caption.weight(.semibold))
                Spacer()
                Text(value ?? "—").font(.caption).monospacedDigit().foregroundStyle(.secondary)
            }
            content
        }
    }
}

private struct Unavailable: View {
    var body: some View {
        Text("unavailable")
            .font(.caption)
            .foregroundStyle(.tertiary)
            .frame(maxWidth: .infinity, maxHeight: .infinity)
    }
}

/// The history flattened into chart points.
private struct ChartData {
    struct Point: Identifiable {
        let id: Int
        let time: Date
        let series: String
        let value: Double
        let pinned: Bool
    }

    struct Latest {
        var cpuPct: Double?
        var memory: Double?
        var chipW: Double?
    }

    var cpu: [Point] = []
    var memory: [Point] = []
    var power: [Point] = []
    var cpuSeries: [String] = []
    var cpuColors: [Color] = []
    var cpuMax = 100.0
    var window: ClosedRange<Date>
    var latest: Latest?

    init(_ history: SystemHistory) {
        let points = history.points
        let end = points.last?.time ?? .now
        window = end.addingTimeInterval(-Double(SystemHistory.capacity))...end
        if let last = points.last {
            latest = Latest(cpuPct: last.cpuPct, memory: last.memoryPressurePct, chipW: last.chipW)
        }

        let tiers = history.tierNames
        var pinned = Set<String>()
        for p in points { pinned.formUnion(p.pinnedCpuPct.keys) }
        let pinnedNames = pinned.sorted()
        // Tier and pinned names could clash with "Total" or each other.
        cpuSeries = ["Total"] + tiers + pinnedNames.map { "\($0) (pinned)" }
        let tierColors: [Color] = [.red, .blue, .green, .teal]
        let pinColors: [Color] = [.orange, .pink, .mint, .brown, .indigo, .yellow]
        cpuColors = [.primary]
            + tiers.indices.map { tierColors[$0 % tierColors.count] }
            + pinnedNames.indices.map { pinColors[$0 % pinColors.count] }

        var id = 0
        func add(_ list: inout [Point], _ time: Date, _ series: String, _ value: Double, pinned: Bool = false) {
            list.append(Point(id: id, time: time, series: series, value: value, pinned: pinned))
            id += 1
        }
        cpu.reserveCapacity(points.count * (1 + tiers.count))
        for p in points {
            add(&cpu, p.time, "Total", p.cpuPct)
            for (i, load) in p.tierLoadPct.enumerated() where i < tiers.count {
                add(&cpu, p.time, tiers[i], load)
            }
            for (name, value) in p.pinnedCpuPct {
                add(&cpu, p.time, "\(name) (pinned)", value, pinned: true)
                cpuMax = max(cpuMax, value)
            }
            if let m = p.memoryPressurePct { add(&memory, p.time, "Memory", m) }
            if let w = p.chipW { add(&power, p.time, "Chip", w) }
        }
        // Pinned processes can use several cores: round the scale up to 100s.
        cpuMax = (cpuMax / 100).rounded(.up) * 100
    }
}
