import Charts
import MetronKit
import SwiftUI

/// The last five minutes in one graph: total CPU (with a light fill), each
/// tier's load, memory pressure (dotted) and pinned names (dashed). The
/// legend sits inside the plot with each series' current value. Power has
/// its own tile, since it isn't a percentage. CPU spikes and alerts are thin
/// rules, recordings are shaded. Hovering shows any moment's figures.
struct HistoryGraph: View {
    let history: SystemHistory
    /// Names pinned now. Only these get a line: the history still holds
    /// names unpinned in the last five minutes.
    let pinned: Set<String>
    /// Read for spikes and alerts in the window.
    let events: EventLog
    let recordings: [RecordingSpan]
    /// Opens a moment in the Timeline, if it was recorded.
    var openMoment: ((Date, _ about: [String]) -> Void)?
    /// Where the pointer is at first, for the pictures.
    var pointer: CGFloat?

    var body: some View {
        let (data, duration) = Perf.timed("charts") { GraphData(history, pinned: pinned) }
        let _ = PerfStats.shared.record("charts", duration)
        let marks = GraphMarkers(
            window: data.window, events: events.entries.lazy.map(\.event), recordings: recordings
        )
        Chart {
            ForEach(marks.spans, id: \.lowerBound) { span in
                RectangleMark(xStart: .value("Start", span.lowerBound), xEnd: .value("End", span.upperBound))
                    .foregroundStyle(.red.opacity(0.08))
            }
            ForEach(data.total) { p in
                AreaMark(x: .value("Time", p.time), y: .value("%", p.value))
                    .foregroundStyle(TierStyle.total.opacity(0.08))
            }
            ForEach(data.lines) { p in
                LineMark(
                    x: .value("Time", p.time),
                    y: .value("%", p.value),
                    series: .value("Series", p.series)
                )
                .foregroundStyle(by: .value("Series", p.series))
                .lineStyle(p.style.stroke)
            }
            ForEach(marks.markers) { m in
                RuleMark(x: .value("Time", m.time))
                    .foregroundStyle(m.kind.color.opacity(0.5))
                    .lineStyle(StrokeStyle(lineWidth: 1))
            }
        }
        .chartForegroundStyleScale(domain: data.series.map(\.name), range: data.series.map(\.color))
        .chartLegend(.hidden)
        .chartXScale(domain: data.window)
        .chartYScale(domain: 0...data.yMax)
        .chartXAxis {
            AxisMarks(values: data.minuteTicks) { _ in
                AxisGridLine(stroke: StrokeStyle(lineWidth: 0.5, dash: [2, 3]))
            }
            AxisMarks(values: [data.window.upperBound]) { _ in
                AxisValueLabel("now", anchor: .topTrailing)
            }
        }
        .chartYAxis {
            AxisMarks(position: .trailing, values: data.yTicks) { value in
                AxisGridLine(stroke: StrokeStyle(lineWidth: 0.5))
                AxisValueLabel {
                    if let v = value.as(Int.self) { Text("\(v)%").font(.caption2) }
                }
            }
        }
        .overlay(alignment: .topLeading) {
            Legend(items: data.series).padding(6).allowsHitTesting(false)
        }
        .chartOverlay { proxy in
            MomentHover(
                proxy: proxy, history: history, markers: marks.markers, openMoment: openMoment, pointer: pointer
            )
        }
        .transaction { $0.animation = nil }
        .accessibilityElement(children: .ignore)
        .accessibilityLabel("CPU, tier load and memory pressure over the last five minutes")
        .accessibilityValue(data.series.compactMap { s in s.value.map { "\(s.label) \(Format.percent($0))" } }
            .joined(separator: ", "))
    }
}

/// Series names with their current values, inside the plot's top-left.
private struct Legend: View {
    let items: [GraphData.Series]

    var body: some View {
        Grid(alignment: .leading, horizontalSpacing: 6, verticalSpacing: 1) {
            ForEach(items, id: \.name) { item in
                GridRow {
                    Swatch(color: item.color, style: item.style)
                    Text(item.label).lineLimit(1)
                    Text(item.value.map(Format.percent) ?? "—")
                        .monospacedDigit()
                        .gridColumnAlignment(.trailing)
                }
            }
        }
        .font(.caption)
        .padding(.horizontal, 7)
        .padding(.vertical, 5)
        .background(.regularMaterial, in: .rect(cornerRadius: 6))
    }
}

private struct Swatch: View {
    let color: Color
    let style: GraphData.LineStyle

    var body: some View {
        Canvas { ctx, size in
            var path = Path()
            path.move(to: CGPoint(x: 0, y: size.height / 2))
            path.addLine(to: CGPoint(x: size.width, y: size.height / 2))
            ctx.stroke(path, with: .color(color), style: style.stroke)
        }
        .frame(width: 14, height: 8)
    }
}

/// The history flattened into chart points.
private struct GraphData {
    enum LineStyle {
        case solid, bold, dotted, dashed

        var stroke: StrokeStyle {
            switch self {
            case .solid: StrokeStyle(lineWidth: 1.5)
            case .bold: StrokeStyle(lineWidth: 2)
            case .dotted: StrokeStyle(lineWidth: 1.5, lineCap: .round, dash: [1, 3])
            case .dashed: StrokeStyle(lineWidth: 1.5, dash: [5, 3])
            }
        }
    }

    struct Series {
        /// Unique key for the chart's colour scale.
        let name: String
        /// What the legend shows.
        let label: String
        let color: Color
        let style: LineStyle
        var value: Double?
    }

    struct Point: Identifiable {
        let id: Int
        let time: Date
        let series: String
        let value: Double
        let style: LineStyle
    }

    var total: [Point] = []
    var lines: [Point] = []
    var series: [Series] = []
    var window: ClosedRange<Date>
    var yMax = 100.0
    var yTicks: [Int] = [50, 100]
    var minuteTicks: [Date] = []

    init(_ history: SystemHistory, pinned pinnedNow: Set<String>) {
        let points = history.points
        let end = points.last?.time ?? .now
        window = end.addingTimeInterval(-Double(SystemHistory.capacity))...end
        minuteTicks = (1..<(SystemHistory.capacity / 60)).map { end.addingTimeInterval(-Double($0 * 60)) }

        let tiers = history.tierNames
        let last = points.last
        // Every pinned name is listed, even without data yet ("—"), so
        // pinning always shows up; unpinned names drop out at once.
        let pinned = pinnedNow.sorted()

        // Keys are prefixed so tier and process names can't collide.
        series.append(Series(name: "total", label: "CPU", color: TierStyle.total, style: .bold, value: last?.cpuPct))
        for (i, name) in tiers.enumerated() {
            series.append(Series(
                name: "tier:\(name)", label: name, color: TierStyle.color(i), style: .solid,
                value: last.flatMap { i < $0.tierLoadPct.count ? $0.tierLoadPct[i] : nil }
            ))
        }
        if points.contains(where: { $0.memoryPressurePct != nil }) {
            series.append(Series(
                name: "memory", label: "Memory pressure", color: TierStyle.memory, style: .dotted,
                value: last?.memoryPressurePct
            ))
        }
        for (i, name) in pinned.enumerated() {
            series.append(Series(
                name: "pin:\(name)", label: name, color: TierStyle.pinned[i % TierStyle.pinned.count],
                style: .dashed, value: last?.pinnedCpuPct[name]
            ))
        }

        var id = 0
        func add(_ time: Date, _ key: String, _ value: Double, _ style: LineStyle) {
            lines.append(Point(id: id, time: time, series: key, value: value, style: style))
            id += 1
        }
        lines.reserveCapacity(points.count * (2 + tiers.count))
        total.reserveCapacity(points.count)
        for p in points {
            total.append(Point(id: total.count, time: p.time, series: "total", value: p.cpuPct, style: .bold))
            add(p.time, "total", p.cpuPct, .bold)
            for (i, load) in p.tierLoadPct.enumerated() where i < tiers.count {
                add(p.time, "tier:\(tiers[i])", load, .solid)
            }
            if let m = p.memoryPressurePct { add(p.time, "memory", m, .dotted) }
            for (name, value) in p.pinnedCpuPct where pinnedNow.contains(name) {
                add(p.time, "pin:\(name)", value, .dashed)
                yMax = max(yMax, value)
            }
        }
        // Pinned processes can use several cores: round the scale up to 100s.
        yMax = (yMax / 100).rounded(.up) * 100
        yTicks = stride(from: 50, through: Int(yMax), by: yMax > 200 ? 100 : 50).map { $0 }
    }
}
