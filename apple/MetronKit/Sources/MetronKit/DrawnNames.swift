import Foundation

/// The process names the Timeline draws as lines. A name keeps its colour for
/// as long as it is drawn, whatever comes and goes around it.
public struct DrawnNames: Equatable, Sendable {
    /// More lines than this can't be told apart.
    public static let most = 5

    public struct Entry: Equatable, Sendable {
        public let name: String
        /// Which of the `most` colours it has.
        public let slot: Int
        /// Drawn for a spike or an alert, until the next one.
        fileprivate var isPassing: Bool
    }

    /// In the order they were added.
    public private(set) var entries: [Entry] = []

    public init() {}

    public var names: [String] { entries.map(\.name) }
    public var isEmpty: Bool { entries.isEmpty }

    public func slot(_ name: String) -> Int? {
        entries.first { $0.name == name }?.slot
    }

    /// The user clicked a name: draw it, or stop drawing it.
    public mutating func toggle(_ name: String) {
        if slot(name) == nil { draw([name]) } else { remove(name) }
    }

    public mutating func remove(_ name: String) {
        entries.removeAll { $0.name == name }
    }

    /// Draws `names` too. The oldest ones make room.
    public mutating func draw(_ names: [String]) {
        add(names, isPassing: false)
    }

    /// Draws the names behind a spike or an alert instead of the last one's.
    /// What the user chose stays.
    public mutating func pass(_ names: [String]) {
        entries.removeAll { $0.isPassing && !names.contains($0.name) }
        add(names, isPassing: true)
    }

    private mutating func add(_ names: [String], isPassing: Bool) {
        for name in names.prefix(Self.most) {
            if let i = entries.firstIndex(where: { $0.name == name }) {
                if !isPassing { entries[i].isPassing = false }
                continue
            }
            if entries.count == Self.most {
                let oldest = entries.firstIndex { !names.contains($0.name) } ?? 0
                entries.remove(at: oldest)
            }
            let slot = (0..<Self.most).first { slot in !entries.contains { $0.slot == slot } } ?? 0
            entries.append(Entry(name: name, slot: slot, isPassing: isPassing))
        }
    }
}

extension Figure: CaseIterable {
    public static let allCases: [Figure] = [.cpu, .gpu, .network]

    public var title: String {
        switch self {
        case .cpu: "CPU"
        case .gpu: "GPU"
        case .network: "Network"
        }
    }

    /// "240%", "1.4 MB/s".
    public func text(_ value: Double) -> String {
        switch self {
        case .cpu, .gpu: value < 9.95 ? String(format: "%.1f%%", value) : "\(Int(value.rounded()))%"
        case .network: ProcessFormat.rate(value)
        }
    }

    /// The top of a graph: a round figure at or above `peak` that doesn't
    /// jump about, and isn't so low that next to nothing fills the graph.
    public func top(peak: Double) -> Double {
        switch self {
        case .cpu: return Self.round(peak, from: 10)
        case .gpu: return 100
        case .network:
            // 100 KB, …, 1 MB, 2 MB, …: round in the units it is shown in.
            var unit = 1024.0
            while peak > 500 * unit, unit < 1_073_741_824 { unit *= 1024 }
            return Self.round(peak / unit, from: unit == 1024 ? 100 : 1) * unit
        }
    }

    /// 1, 2, 5, 10, 20, 50, …
    private static func round(_ value: Double, from least: Double) -> Double {
        var (top, step) = (least, 0)
        while top < value {
            top *= step % 3 == 1 ? 2.5 : 2
            step += 1
        }
        return top
    }
}

extension ProcessArrangement {
    /// The process names a row stands for in the history: its own, or an
    /// app's busiest.
    public func historyNames(_ pid: Int32) -> [String] {
        if pid > 0 { return rows[pid].map { [$0.name] } ?? [] }
        let busiest = rows.values
            .filter { $0.pid > 0 && $0.appId.map(AppInfo.rowId) == pid }
            .sorted { ($0.cpuAvgPct ?? 0, $1.name) > ($1.cpuAvgPct ?? 0, $0.name) }
        var names: [String] = []
        for row in busiest where !names.contains(row.name) { names.append(row.name) }
        return Array(names.prefix(DrawnNames.most))
    }
}
