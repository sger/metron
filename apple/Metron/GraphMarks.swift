import Charts
import MetronKit
import SwiftUI

// The bubbles over the graphs: marks in the Timeline, any moment in the live
// graph.

extension GraphMarker.Kind {
    var color: Color {
        switch self {
        case .spike: .orange
        case .alert: .red
        }
    }
}

/// Tracks the pointer over the plot and, near a marker, shows its names
/// and details in a bubble.
struct MarkerHover: View {
    let proxy: ChartProxy
    let markers: [GraphMarker]
    @Binding var hovered: Date?
    /// Says the day too, for graphs longer than one.
    var showsDay = false

    /// How close, in points, the pointer must be to a marker.
    private static let reach: CGFloat = 6

    var body: some View {
        GeometryReader { geo in
            let plot = proxy.plotFrame.map { geo[$0] } ?? .zero
            Rectangle()
                .fill(.clear)
                .contentShape(Rectangle())
                .onContinuousHover { phase in
                    switch phase {
                    case let .active(point):
                        let x = point.x - plot.minX
                        let near = markers
                            .compactMap { m in proxy.position(forX: m.time).map { (m, abs($0 - x)) } }
                            .filter { $0.1 <= Self.reach }
                            .min { $0.1 < $1.1 }
                        if hovered != near?.0.time { hovered = near?.0.time }
                    case .ended:
                        if hovered != nil { hovered = nil }
                    }
                }
            if let m = markers.last(where: { $0.time == hovered }), let x = proxy.position(forX: m.time) {
                let width: CGFloat = 240
                let left = x + plot.minX + 6
                MarkerBubble(marker: m, time: showsDay ? .abbreviated : .omitted)
                    .frame(maxWidth: width, alignment: .leading)
                    .fixedSize()
                    .offset(
                        x: left + width > geo.size.width ? max(0, x + plot.minX - width - 6) : left,
                        y: plot.minY + 4
                    )
                    .allowsHitTesting(false)
            }
        }
    }
}

/// The live graph under the pointer: a line, and a bubble with that second's
/// figures and who was busy. A click opens the moment in the Timeline.
///
/// It keeps where the pointer is, not which moment, because the graph moves
/// on under it. Only this layer redraws while the pointer moves, never the
/// chart.
struct MomentHover: View {
    let proxy: ChartProxy
    let history: SystemHistory
    let markers: [GraphMarker]
    /// Nil when nothing records in the background.
    let openMoment: ((Date, _ about: [String]) -> Void)?
    /// Points from the plot's left edge.
    @State var pointer: CGFloat?

    private static let width: CGFloat = 220
    /// How close, in points, the pointer must be to a marker.
    private static let reach: CGFloat = 6

    var body: some View {
        GeometryReader { geo in
            let plot = proxy.plotFrame.map { geo[$0] } ?? .zero
            Rectangle()
                .fill(.clear)
                .contentShape(Rectangle())
                .onContinuousHover { phase in
                    switch phase {
                    case .active(let point):
                        let x = point.x - plot.minX
                        pointer = x >= 0 && x <= plot.width ? x : nil
                    case .ended:
                        pointer = nil
                    }
                }
                .onTapGesture { location in
                    let x = location.x - plot.minX
                    if let mark = marker(x) {
                        openMoment?(mark.time, mark.names)
                    } else if let time = moment(x)?.time {
                        openMoment?(time, [])
                    }
                }
            if let pointer, let point = moment(pointer), let x = proxy.position(forX: point.time) {
                let left = x + plot.minX
                Rectangle()
                    .fill(.secondary)
                    .frame(width: 1, height: plot.height)
                    .offset(x: left, y: plot.minY)
                    .allowsHitTesting(false)
                MomentBubble(point: point, tiers: history.tierNames, marker: marker(pointer), canOpen: openMoment != nil)
                    .frame(width: Self.width, alignment: .leading)
                    .fixedSize()
                    .offset(
                        x: left + 8 + Self.width > geo.size.width ? max(0, left - 8 - Self.width) : left + 8,
                        y: plot.minY + 4
                    )
                    .allowsHitTesting(false)
            }
        }
    }

    private func moment(_ x: CGFloat) -> SystemPoint? {
        proxy.value(atX: x, as: Date.self).flatMap(history.point)
    }

    private func marker(_ x: CGFloat) -> GraphMarker? {
        markers.compactMap { m in proxy.position(forX: m.time).map { (m, abs($0 - x)) } }
            .filter { $0.1 <= Self.reach }
            .min { $0.1 < $1.1 }?.0
    }
}

private struct MomentBubble: View {
    let point: SystemPoint
    let tiers: [String]
    let marker: GraphMarker?
    let canOpen: Bool

    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            HStack {
                Text(point.time.formatted(date: .omitted, time: .standard)).fontWeight(.semibold)
                Spacer()
                if let w = point.chipW { Text(Format.watts(w)).foregroundStyle(.secondary) }
            }
            if let marker {
                Label(marker.detail, systemImage: marker.kind == .alert ? "bell.fill" : "bolt.fill")
                    .foregroundStyle(marker.kind.color)
                    .lineLimit(2)
            }
            Text(figures).foregroundStyle(.secondary).lineLimit(2)
            if !point.busiest.isEmpty {
                VStack(spacing: 1) {
                    ForEach(point.busiest, id: \.name) { busy in
                        HStack {
                            Text(busy.count > 1 ? "\(busy.name) (\(busy.count))" : busy.name)
                                .lineLimit(1).truncationMode(.middle)
                            Spacer(minLength: 8)
                            Text(busy.load)
                        }
                    }
                }
            }
            if canOpen { Text("Click to open in the Timeline").font(.caption2).foregroundStyle(.secondary) }
        }
        .font(.caption)
        .monospacedDigit()
        .padding(.horizontal, 8)
        .padding(.vertical, 6)
        .background(.regularMaterial, in: .rect(cornerRadius: 6))
    }

    private var figures: String {
        var parts = ["CPU \(Format.percent(point.cpuPct))"]
        parts += zip(tiers, point.tierLoadPct).map { "\($0) \(Format.percent($1))" }
        if let gpu = point.gpuPct { parts.append("GPU \(Format.percent(gpu))") }
        // Wraps between figures only.
        return parts.map { $0.replacing(" ", with: "\u{A0}") }.joined(separator: " · ")
    }
}

private struct MarkerBubble: View {
    let marker: GraphMarker
    var time: Date.FormatStyle.DateStyle = .omitted

    var body: some View {
        VStack(alignment: .leading, spacing: 2) {
            Label(
                marker.kind == .alert ? "Alert" : "CPU spike",
                systemImage: marker.kind == .alert ? "bell.fill" : "bolt.fill"
            )
            .font(.caption.weight(.semibold))
            .foregroundStyle(marker.kind.color)
            Text(marker.detail)
                .font(.caption)
                .lineLimit(6)
            Text(marker.time.formatted(date: time, time: .standard))
                .font(.caption2)
                .foregroundStyle(.secondary)
        }
        .padding(.horizontal, 7)
        .padding(.vertical, 5)
        .background(.regularMaterial, in: .rect(cornerRadius: 6))
    }
}
