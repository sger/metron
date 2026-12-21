import CoreGraphics
import Foundation

// The geometry of the small history lines (grid cells and the power tile):
// values and times in, points out. Pure, so `swift test` covers it.

public enum SparklineShape {
    /// Points in a `size` box with the origin at the bottom left. The right
    /// edge is `end` and the left edge is `window` seconds earlier; older
    /// values are left out. `top` is the value at the upper edge.
    public static func points(
        _ values: [(time: Date, value: Double)],
        end: Date,
        window: TimeInterval,
        top: Double,
        size: CGSize
    ) -> [CGPoint] {
        guard window > 0, top > 0, size.width > 0, size.height > 0 else { return [] }
        return values.compactMap { time, value in
            let age = end.timeIntervalSince(time)
            guard age >= 0, age <= window else { return nil }
            return CGPoint(
                x: size.width * (1 - age / window),
                y: size.height * min(max(value / top, 0), 1)
            )
        }
    }

    /// The top of a line of power or traffic: a little above its peak, but
    /// at least `least`, so next to nothing doesn't fill the graph.
    public static func top(peak: Double, least: Double) -> Double {
        max(peak * 1.05, least)
    }

    /// The top of a process's CPU line: its own peak, but at least 10 %, so
    /// an idle process looks flat instead of noisy.
    public static func cpuTop(_ points: [ProcessPoint]) -> Double {
        max(points.lazy.map(\.cpuPct).max() ?? 0, 10)
    }
}
