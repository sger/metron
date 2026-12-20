import Foundation

// Session totals per process name: how much CPU each name used, its peak,
// how often it spiked, started and exited. Updated once per tick from the
// snapshot. Pure, so `swift test` covers it.

public struct InsightRow: Sendable, Equatable, Identifiable {
    public var id: String { name }
    public let name: String
    /// CPU time used while Metron watched, summed over every process with
    /// this name. Restricted processes don't report CPU, so they add none.
    public var cpuSeconds: Double = 0
    /// The highest per-tick CPU % of all processes with this name together.
    public var peakCpuPct: Double = 0
    public var peakTime: Date?
    public var spikes = 0
    public var lastSpike: Date?
    public var starts = 0
    public var exits = 0

    public init(name: String) {
        self.name = name
    }
}

public struct Insights: Sendable {
    public private(set) var rows: [String: InsightRow] = [:]
    /// When counting began (the first snapshot after a reset).
    public private(set) var since: Date?
    /// The previous snapshot's processes, for starts and exits.
    private var previous: [ProcessKey: String]?

    public init() {}

    /// Adds one tick. `events` are that tick's events; only spikes are read
    /// (starts and exits come from comparing snapshots, so a flood summary
    /// in the event log still counts every process).
    public mutating func ingest(_ s: Snapshot, events: [MetronEvent]) {
        let time = s.date
        if since == nil { since = time }
        let interval = s.intervalMs / 1000

        var tickCpu: [String: Double] = [:]
        var current: [ProcessKey: String] = [:]
        current.reserveCapacity(s.processes.count)
        for row in s.processes {
            current[ProcessKey(row)] = row.name
            if let cpu = row.cpuPct { tickCpu[row.name, default: 0] += cpu }
        }
        for (name, cpu) in tickCpu {
            update(name) { r in
                r.cpuSeconds += cpu / 100 * interval
                if cpu > r.peakCpuPct {
                    r.peakCpuPct = cpu
                    r.peakTime = time
                }
            }
        }
        if let previous {
            for (key, name) in current where previous[key] == nil {
                update(name) { $0.starts += 1 }
            }
            for (key, name) in previous where current[key] == nil {
                update(name) { $0.exits += 1 }
            }
        }
        previous = current
        for event in events where event.kind == .spike {
            update(event.name) { r in
                r.spikes += 1
                r.lastSpike = event.time
            }
        }
    }

    /// Start counting again from the next snapshot.
    public mutating func reset() {
        rows = [:]
        since = nil
        previous = nil
    }

    private mutating func update(_ name: String, _ change: (inout InsightRow) -> Void) {
        change(&rows[name, default: InsightRow(name: name)])
    }
}
