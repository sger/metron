import os

/// Timing for the per-tick work: one snapshot per second with 500+ rows
/// and no dropped frames.
///
/// Every interval is a Points of Interest signpost, visible in Instruments.
/// Debug builds also log p50/p99/max of each interval every 60 ticks:
///
///     log stream --predicate 'subsystem == "com.spirosgerokostas.metron"'
///
/// - `tick`: the Rust sample plus the FFI conversion (on the sampler actor).
/// - `arrange`: scope, filter, tree and sort (main actor).
/// - `outline`: the NSOutlineView update (main actor).
/// - `history`: graphs' and inspector's histories plus the event log (main actor).
/// - `charts`: building the graphs' data (main actor, in the view's body).
enum Perf {
    static let subsystem = "com.spirosgerokostas.metron"
    static let signposter = OSSignposter(subsystem: subsystem, category: .pointsOfInterest)
    static let log = Logger(subsystem: subsystem, category: "perf")

    /// Run `body` inside a signpost interval and return how long it took.
    static func timed<T>(_ name: StaticString, _ body: () throws -> T) rethrows -> (T, Duration) {
        let state = signposter.beginInterval(name, id: signposter.makeSignpostID())
        let start = ContinuousClock.now
        defer { signposter.endInterval(name, state) }
        let value = try body()
        return (value, ContinuousClock.now - start)
    }
}

/// Collects interval durations and, in Debug builds, logs a summary every
/// 60 ticks.
@MainActor
final class PerfStats {
    static let shared = PerfStats()

    private var samples: [String: [Double]] = [:]
    private var ticks = 0

    func record(_ name: String, _ duration: Duration) {
        #if DEBUG
        let ms = Double(duration.components.seconds) * 1e3
            + Double(duration.components.attoseconds) / 1e15
        samples[name, default: []].append(ms)
        #endif
    }

    func tickDone(processes: Int, shown: Int) {
        #if DEBUG
        ticks += 1
        guard ticks % 60 == 0 else { return }
        let parts = ["tick", "arrange", "outline", "history", "charts"].compactMap { name -> String? in
            guard var values = samples[name], !values.isEmpty else { return nil }
            values.sort()
            let pick = { (q: Double) in values[min(values.count - 1, Int(q * Double(values.count)))] }
            return String(
                format: "%@ p50 %.2f p99 %.2f max %.2f ms (n=%d)",
                name, pick(0.5), pick(0.99), values.last!, values.count
            )
        }
        Perf.log.notice(
            "\(processes) processes, \(shown) shown · \(parts.joined(separator: " · "), privacy: .public)"
        )
        samples.removeAll(keepingCapacity: true)
        #endif
    }
}
