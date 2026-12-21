import Foundation

// Which rows the grid highlights: processes that just started, and those that
// just exited, whose last row stays a moment longer. Fed one snapshot per
// tick. Pure, so `swift test` covers it.

public struct RowLinger: Sendable {
    /// How long a new process counts as new.
    public static let freshFor: TimeInterval = 2
    /// How long an exited process's last row stays.
    public static let exitedFor: TimeInterval = 3
    /// At most this many exited rows stay, so a build that ends dozens of
    /// processes a second doesn't fill the grid with them.
    public static let limit = 20

    /// Pids of processes that started in the last `freshFor` seconds.
    public private(set) var fresh: Set<Int32> = []
    /// The last rows of processes that exited in the last `exitedFor`
    /// seconds, longest-running first.
    public private(set) var exited: [ProcessRow] = []

    private var previous: [ProcessKey: ProcessRow]?
    private var startedAt: [ProcessKey: Date] = [:]
    private var goneAt: [ProcessKey: (row: ProcessRow, time: Date)] = [:]

    public init() {}

    /// The first snapshot only sets the baseline.
    public mutating func ingest(_ s: Snapshot) {
        let now = s.date
        var current: [ProcessKey: ProcessRow] = [:]
        current.reserveCapacity(s.processes.count)
        for row in s.processes { current[ProcessKey(row)] = row }
        defer { previous = current }

        if let previous {
            for key in current.keys where previous[key] == nil { startedAt[key] = now }
            for (key, row) in previous where current[key] == nil { goneAt[key] = (row, now) }
        }
        startedAt = startedAt.filter { current[$0.key] != nil && now.timeIntervalSince($0.value) < Self.freshFor }
        // A pid that is running again belongs to another process now.
        let running = Set(s.processes.lazy.map(\.pid))
        goneAt = goneAt.filter {
            !running.contains($0.key.pid) && now.timeIntervalSince($0.value.time) < Self.exitedFor
        }

        fresh = Set(startedAt.keys.map(\.pid))
        // Two exits of one pid can overlap; the later one wins.
        var byPid: [Int32: (row: ProcessRow, time: Date)] = [:]
        for gone in goneAt.values where byPid[gone.row.pid].map({ $0.time < gone.time }) ?? true {
            byPid[gone.row.pid] = gone
        }
        exited = byPid.values.map(\.row)
            .sorted {
                let (a, b) = ($0.startTimeMs ?? .max, $1.startTimeMs ?? .max)
                return a != b ? a < b : $0.pid < $1.pid
            }
        if exited.count > Self.limit { exited.removeLast(exited.count - Self.limit) }
    }
}
