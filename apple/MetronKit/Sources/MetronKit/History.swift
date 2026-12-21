import Foundation

// Rolling histories for the graphs and the inspector. Pure: fed one snapshot
// per tick, so `swift test` covers them.

/// A fixed-capacity buffer that drops its oldest element when full. Indexed
/// oldest first.
public struct RingBuffer<Element>: RandomAccessCollection {
    public let capacity: Int
    private var storage: [Element] = []
    /// Index in `storage` of the oldest element once the buffer is full.
    private var head = 0

    public init(capacity: Int) {
        precondition(capacity > 0, "a ring buffer needs room for one element")
        self.capacity = capacity
        storage.reserveCapacity(capacity)
    }

    public var startIndex: Int { 0 }
    public var endIndex: Int { storage.count }

    public subscript(position: Int) -> Element {
        storage[(head + position) % storage.count]
    }

    public mutating func append(_ element: Element) {
        if storage.count < capacity {
            storage.append(element)
        } else {
            storage[head] = element
            head = (head + 1) % capacity
        }
    }
}

extension RingBuffer: Sendable where Element: Sendable {}

/// Identifies one process across ticks. PIDs get reused, so the start time
/// is part of the key; it is nil for restricted processes, which then match
/// on PID alone.
public struct ProcessKey: Hashable, Sendable {
    public var pid: Int32
    public var startTimeMs: UInt64?

    public init(pid: Int32, startTimeMs: UInt64?) {
        self.pid = pid
        self.startTimeMs = startTimeMs
    }

    public init(_ row: ProcessRow) {
        self.init(pid: row.pid, startTimeMs: row.startTimeMs)
    }
}

extension Snapshot {
    /// When the snapshot was taken.
    public var date: Date { Date(timeIntervalSince1970: Double(takenAtMs) / 1000) }
}

/// One tick of system-wide figures for the graphs.
public struct SystemPoint: Sendable, Equatable {
    public var time: Date
    public var cpuPct: Double
    /// Load per tier, indexed like `Snapshot.tiers`.
    public var tierLoadPct: [Double]
    public var memoryPressurePct: Double?
    public var chipW: Double?
    public var gpuPct: Double?
    /// Bytes per second.
    public var netInPerS: Double?
    public var netOutPerS: Double?
    public var diskReadPerS: Double?
    public var diskWrittenPerS: Double?
    public var batteryPct: Double?
    /// The three names that used the most CPU, busiest first.
    public var busiest: [BusyName] = []
    /// Summed CPU % of all processes with each pinned name. A name with no
    /// running process, or only restricted ones (macOS reports no CPU for
    /// other users' processes), is absent, so its line has a gap instead
    /// of a false 0 %.
    public var pinnedCpuPct: [String: Double]
}

/// The last five minutes of system figures, one point per tick. Ticks come
/// every second, or every three while nobody can see a window.
public struct SystemHistory: Sendable {
    /// Seconds, and points at one a second.
    public static let capacity = 300

    /// Oldest first.
    public private(set) var points: [SystemPoint] = []

    /// The point nearest to `time`, unless nothing was sampled around then.
    public func point(near time: Date) -> SystemPoint? {
        let nearest = points.min { abs($0.time.timeIntervalSince(time)) < abs($1.time.timeIntervalSince(time)) }
        return nearest.flatMap { abs($0.time.timeIntervalSince(time)) <= 3 ? $0 : nil }
    }

    /// Tier names from the newest snapshot, indexed like `tierLoadPct`.
    public private(set) var tierNames: [String] = []

    public init() {}

    public mutating func append(_ s: Snapshot, pinned: Set<String>) {
        var pinnedCpu: [String: Double] = [:]
        if !pinned.isEmpty {
            for row in s.processes where pinned.contains(row.name) {
                guard let cpu = row.cpuPct else { continue } // restricted
                pinnedCpu[row.name, default: 0] += cpu
            }
        }
        tierNames = s.tiers.map(\.name)
        points.append(SystemPoint(
            time: s.date,
            cpuPct: s.cpuTotalPct,
            tierLoadPct: s.tiers.map(\.loadPct),
            memoryPressurePct: s.memory?.pressurePct.map(Double.init),
            chipW: s.power?.chipW,
            gpuPct: s.gpu?.activePct,
            netInPerS: s.network?.inPerS,
            netOutPerS: s.network?.outPerS,
            diskReadPerS: s.disk?.readPerS,
            diskWrittenPerS: s.disk?.writtenPerS,
            batteryPct: s.battery?.chargePct,
            busiest: busiestNames(s.processes, limit: 3),
            pinnedCpuPct: pinnedCpu
        ))
        let start = s.date.addingTimeInterval(-Double(Self.capacity))
        let old = max(points.prefix { $0.time < start }.count, points.count - Self.capacity)
        if old > 0 { points.removeFirst(old) }
    }
}

/// One tick of one process's CPU.
public struct ProcessPoint: Sendable, Equatable {
    public var time: Date
    public var cpuPct: Double
}

/// The last 60 s of CPU % for every process that reports it, and for every
/// app (under the key of its row). Processes that
/// exit are dropped, and a reused PID starts with an empty history.
public struct ProcessHistory: Sendable {
    public static let capacity = 60

    private var series: [ProcessKey: RingBuffer<ProcessPoint>] = [:]

    public init() {}

    public var count: Int { series.count }

    public mutating func append(_ s: Snapshot) {
        let time = s.date
        var next: [ProcessKey: RingBuffer<ProcessPoint>] = [:]
        next.reserveCapacity(s.processes.count)
        func add(_ cpu: Double, to key: ProcessKey) {
            // Move the buffer out so appending doesn't copy it.
            var buffer = series.removeValue(forKey: key)
                ?? RingBuffer(capacity: ProcessHistory.capacity)
            buffer.append(ProcessPoint(time: time, cpuPct: cpu))
            next[key] = buffer
        }
        var apps: [UInt64: Double] = [:]
        for row in s.processes {
            // Restricted rows have no CPU figure to plot.
            guard let cpu = row.cpuPct else { continue }
            add(cpu, to: ProcessKey(row))
            if let app = row.appId { apps[app, default: 0] += cpu }
        }
        for (app, cpu) in apps { add(cpu, to: ProcessKey(pid: AppInfo.rowId(app), startTimeMs: nil)) }
        series = next
    }

    /// Oldest first; empty for an unknown or restricted process.
    public func points(for key: ProcessKey) -> [ProcessPoint] {
        series[key].map { recent(Array($0)) } ?? []
    }

    /// While the window was hidden, points came further apart, so there can
    /// be some that are older than a minute.
    private func recent(_ points: [ProcessPoint]) -> [ProcessPoint] {
        guard let end = points.last?.time else { return points }
        let start = end.addingTimeInterval(-Double(Self.capacity))
        guard let first = points.first, first.time < start else { return points }
        return Array(points.drop { $0.time < start })
    }

    /// Several processes added up, as far back as the longest-running one.
    public func points(for keys: [ProcessKey]) -> [ProcessPoint] {
        if keys.count == 1 { return points(for: keys[0]) }
        // Every series ends with the newest tick and has no gaps, so the
        // same distance from the end is the same moment.
        let all = keys.compactMap { series[$0] }
        guard var sum = all.max(by: { $0.count < $1.count }).map(Array.init) else { return [] }
        for i in sum.indices { sum[i].cpuPct = 0 }
        for one in all {
            let offset = sum.count - one.count
            for i in one.indices { sum[offset + i].cpuPct += one[i].cpuPct }
        }
        return recent(sum)
    }
}
