import Charts
import MetronKit
import SwiftUI

// The spike and alert marks that the live graph and the Timeline share.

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
