import Foundation

// The event log: process starts and exits and CPU spikes, found by comparing
// consecutive snapshots, plus thermal, frontmost-app, recording and alert
// events that the app adds. Pure, so `swift test` covers it.

public struct MetronEvent: Sendable, Equatable {
    public enum Kind: String, Sendable, CaseIterable {
        case started, exited, spike, thermal, frontmost, recording, alert
    }

    public var time: Date
    public var kind: Kind
    /// The process, when the event is about exactly one.
    public var pid: Int32?
    public var name: String
    public var detail: String

    public init(time: Date, kind: Kind, pid: Int32? = nil, name: String, detail: String = "") {
        self.time = time
        self.kind = kind
        self.pid = pid
        self.name = name
        self.detail = detail
    }
}

/// Finds process events between consecutive snapshots.
public struct EventDetector: Sendable {
    /// A spike is CPU % at or above this…
    public static let spikePct = 80.0
    /// …while the 60 s average is below this. The process can spike again
    /// once its CPU % falls back below it.
    public static let quietPct = 20.0
    /// More starts (or exits) than this in one tick become one summary line.
    public static let floodLimit = 20
    /// Exits of processes that ran at least this long are always listed one
    /// by one, so a build's churn doesn't hide them.
    public static let longLived: TimeInterval = 10

    private var previous: [ProcessKey: ProcessRow]?
    /// Processes that spiked and haven't calmed down yet.
    private var fired: Set<ProcessKey> = []

    public init() {}

    /// The events since the previous snapshot. The first snapshot only sets
    /// the baseline.
    public mutating func ingest(_ s: Snapshot) -> [MetronEvent] {
        let time = s.date
        var current: [ProcessKey: ProcessRow] = [:]
        current.reserveCapacity(s.processes.count)
        for row in s.processes { current[ProcessKey(row)] = row }
        defer { previous = current }

        var events: [MetronEvent] = []
        if let previous {
            let started = s.processes.filter { previous[ProcessKey($0)] == nil }
            let exited = previous.filter { current[$0.key] == nil }.map(\.value)
                .sorted { $0.pid < $1.pid }
            events += Self.lifecycle(.exited, exited, time: time, names: previous)
            events += Self.lifecycle(.started, started, time: time, names: current)
        }

        fired = fired.filter { current[$0] != nil }
        for row in s.processes {
            guard let cpu = row.cpuPct else { continue } // restricted
            let key = ProcessKey(row)
            if cpu < Self.quietPct {
                fired.remove(key)
            } else if cpu >= Self.spikePct,
                      (row.cpuAvgPct ?? cpu) < Self.quietPct,
                      fired.insert(key).inserted {
                events.append(MetronEvent(
                    time: time, kind: .spike, pid: row.pid, name: row.name,
                    detail: String(format: "%.0f%% CPU, 60 s average %.1f%%", cpu, row.cpuAvgPct ?? cpu)
                ))
            }
        }
        return events
    }

    private static func lifecycle(
        _ kind: MetronEvent.Kind,
        _ rows: [ProcessRow],
        time: Date,
        names: [ProcessKey: ProcessRow]
    ) -> [MetronEvent] {
        guard !rows.isEmpty else { return [] }
        var listed = rows
        var summary: [MetronEvent] = []
        if rows.count > floodLimit {
            let churn: [ProcessRow]
            if kind == .exited {
                let now = time.timeIntervalSince1970
                let isLongLived = { (row: ProcessRow) in
                    row.startTimeMs.map { now - Double($0) / 1000 >= longLived } ?? false
                }
                listed = rows.filter(isLongLived)
                churn = rows.filter { !isLongLived($0) }
            } else {
                listed = []
                churn = rows
            }
            if churn.count > floodLimit - listed.count {
                let verb = kind == .started ? "started" : "exited"
                let others = listed.isEmpty ? "" : " more"
                summary = [MetronEvent(
                    time: time, kind: kind,
                    name: "\(churn.count)\(others) processes \(verb)",
                    detail: topNames(churn)
                )]
            } else {
                listed = rows
            }
        }
        let byPid = Dictionary(names.values.map { ($0.pid, $0.name) }, uniquingKeysWith: { a, _ in a })
        return summary + listed.map { row in
            var detail: [String] = []
            if kind == .started, let pp = row.ppid, pp != row.pid, let parent = byPid[pp] {
                detail.append("parent \(parent) (\(pp))")
            }
            if kind == .exited, let start = row.startTimeMs {
                let lived = time.timeIntervalSince1970 - Double(start) / 1000
                detail.append("ran \(duration(lived))")
            }
            if let user = row.user { detail.append(user) }
            return MetronEvent(
                time: time, kind: kind, pid: row.pid, name: row.name,
                detail: detail.joined(separator: " · ")
            )
        }
    }

    /// "clang ×120, ld ×8, swift-frontend ×3, …": the five most common names.
    static func topNames(_ rows: [ProcessRow]) -> String {
        var counts: [String: Int] = [:]
        for row in rows { counts[row.name, default: 0] += 1 }
        let top = counts.sorted { $0.value != $1.value ? $0.value > $1.value : $0.key < $1.key }
        var parts = top.prefix(5).map { $0.value > 1 ? "\($0.key) ×\($0.value)" : $0.key }
        if top.count > 5 { parts.append("…") }
        return parts.joined(separator: ", ")
    }
}

/// "45 s", "3 m 12 s", "2 h 5 m", "3 d 4 h".
public func duration(_ seconds: Double) -> String {
    let s = Int(max(0, seconds).rounded())
    switch s {
    case ..<60: return "\(s) s"
    case ..<3600: return "\(s / 60) m \(s % 60) s"
    case ..<86400: return "\(s / 3600) h \(s % 3600 / 60) m"
    default: return "\(s / 86400) d \(s % 86400 / 3600) h"
    }
}

/// The newest events, capped at `capacity`. Each gets a sequence number so
/// lists can identify it.
public struct EventLog: Sendable {
    public static let capacity = 2000

    public struct Entry: Identifiable, Sendable, Equatable {
        public let id: Int
        public let event: MetronEvent
    }

    public private(set) var entries = RingBuffer<Entry>(capacity: EventLog.capacity)
    private var nextId = 0

    public init() {}

    public mutating func append(_ events: [MetronEvent]) {
        for event in events {
            entries.append(Entry(id: nextId, event: event))
            nextId += 1
        }
    }

    public mutating func append(_ event: MetronEvent) {
        append([event])
    }
}

extension ProcessInfo.ThermalState {
    /// "Nominal", "Fair", "Serious" or "Critical".
    public var name: String {
        switch self {
        case .nominal: "Nominal"
        case .fair: "Fair"
        case .serious: "Serious"
        case .critical: "Critical"
        @unknown default: "Unknown"
        }
    }
}
