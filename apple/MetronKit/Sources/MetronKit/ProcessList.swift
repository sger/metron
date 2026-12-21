import Foundation

// Pure arranging logic for the process grid: scope, filter, tree and sort.
// No AppKit here, so `swift test` covers it.

/// All processes, or only those that used CPU recently.
public enum ProcessScope: String, CaseIterable, Sendable {
    case all
    case active
}

/// Parent/child tree, or one flat list.
public enum ProcessLayout: String, CaseIterable, Sendable {
    case tree
    case flat
}

/// The process grid's columns, in their default order.
public enum ProcessColumn: String, CaseIterable, Sendable {
    case name, pid, user, status, threads, cpu, cpuAvg, history, topTier, cpuTime, footprint, diskIO, wakeups, energy, qos, nice, demoted

    public var title: String {
        switch self {
        case .name: "Name"
        case .pid: "PID"
        case .user: "User"
        case .status: "Status"
        case .threads: "Threads"
        case .cpu: "CPU %"
        case .cpuAvg: "CPU avg"
        case .history: "CPU, 60 s"
        case .topTier: "Fast tier"
        case .cpuTime: "CPU time"
        case .footprint: "Memory"
        case .diskIO: "Disk I/O"
        case .wakeups: "Wakeups"
        case .energy: "Energy"
        case .qos: "QoS"
        case .nice: "Nice"
        case .demoted: "Demoted"
        }
    }

    /// The title with the fastest tier's own name ("Super %"), since tier
    /// names come from macOS.
    public func title(topTier: String?) -> String {
        self == .topTier ? topTier.map { "\($0) %" } ?? title : title
    }

    /// Which figure the column shows, for its header.
    public func help(topTier: String?) -> String? {
        switch self {
        case .cpu:
            "Share of one core over the last tick: 200% is two busy cores."
        case .cpuAvg:
            "Share of one core, averaged over the last 60 s."
        case .history:
            "CPU % over the last 60 s, each line scaled to its own peak (at least 10%)."
        case .topTier:
            "The part of CPU % that ran on \(topTier ?? "the fastest tier's") cores. "
                + "The rest ran on the other tier."
        case .energy:
            "Average power over the last tick, from macOS's per-process energy counter."
        case .qos:
            "How urgent macOS considers the work: the class that used the most CPU "
                + "this tick, or over the process's life when it is idle."
        default:
            nil
        }
    }

    /// The sparkline has no single value to sort by; "CPU avg" covers the
    /// same 60 s.
    public var isSortable: Bool { self != .history }

    /// Text columns sort A–Z first; numbers sort biggest first.
    public var defaultAscending: Bool {
        switch self {
        case .name, .user, .pid, .status, .qos: true
        default: false
        }
    }

    public var isNumeric: Bool {
        switch self {
        case .name, .user, .status, .history, .qos, .demoted: false
        default: true
        }
    }
}

public struct ProcessQuery: Equatable, Sendable {
    public var scope: ProcessScope
    public var layout: ProcessLayout
    public var filter: String
    public var sort: ProcessColumn
    public var ascending: Bool
    /// Process names kept at the top and always shown, whatever the scope
    /// and filter.
    public var pinned: Set<String>

    public init(
        scope: ProcessScope = .all,
        layout: ProcessLayout = .tree,
        filter: String = "",
        sort: ProcessColumn = .cpu,
        ascending: Bool = false,
        pinned: Set<String> = []
    ) {
        self.scope = scope
        self.layout = layout
        self.filter = filter
        self.sort = sort
        self.ascending = ascending
        self.pinned = pinned
    }
}

/// What the grid shows: an ordered forest of pids.
public struct ProcessArrangement: Sendable {
    /// Shape of the forest. Equal shapes mean only the numbers changed.
    public struct Shape: Equatable, Sendable {
        public var roots: [Int32] = []
        public var children: [Int32: [Int32]] = [:]
        /// Ancestors shown only to keep the tree intact: they are outside the
        /// scope or don't match the filter.
        public var context: Set<Int32> = []

        public init() {}
    }

    public var shape = Shape()
    public var rows: [Int32: ProcessRow] = [:]
    /// Shown rows whose name is pinned.
    public var pinned: Set<Int32> = []
    /// The rows of processes that have already exited.
    public var exited: Set<Int32> = []
    /// Running processes that match the scope and filter (context ancestors
    /// excluded).
    public internal(set) var matchedCount = 0

    public init() {}

    public var roots: [Int32] { shape.roots }
    public var context: Set<Int32> { shape.context }

    public func children(of pid: Int32) -> [Int32] {
        shape.children[pid] ?? []
    }

    /// This tick's figures in the order and tree of `old`. Processes that
    /// started since then wait for the next new order; those that are gone
    /// keep their last row, marked as exited.
    public func keepingOrder(of old: ProcessArrangement) -> ProcessArrangement {
        var result = self
        result.shape = old.shape
        let shown = old.shape.roots + old.shape.children.values.joined()
        for pid in shown where result.rows[pid] == nil {
            result.rows[pid] = old.rows[pid]
            result.exited.insert(pid)
        }
        return result
    }
}

/// Used at least 0.1 % of a core on average over the last 60 s, or 1 % this
/// tick. Restricted rows have no CPU figures, so they never count as active.
///
/// Many idle helpers wake for a moment every few seconds. Counting any CPU at
/// all made 40 of them a second flick in and out of the list, which was half
/// of the app's own CPU use.
public func isActive(_ row: ProcessRow) -> Bool {
    (row.cpuPct ?? 0) >= 1 || (row.cpuAvgPct ?? 0) >= 0.1
}

/// Case-insensitive match on name or user; digits also match a PID prefix.
public func matches(_ row: ProcessRow, filter: String) -> Bool {
    let needle = filter.trimmingCharacters(in: .whitespaces)
    if needle.isEmpty { return true }
    if row.name.range(of: needle, options: .caseInsensitive) != nil { return true }
    if let user = row.user, user.range(of: needle, options: .caseInsensitive) != nil { return true }
    return needle.allSatisfy(\.isASCIIDigit) && String(row.pid).hasPrefix(needle)
}

/// Arranges `rows` for the grid. `exited` are last rows of processes that are
/// gone (see `RowLinger`); they follow the scope, filter and sort like any
/// other, but a running process with the same pid wins.
public func arrange(
    _ rows: [ProcessRow], exited: [ProcessRow] = [], query: ProcessQuery
) -> ProcessArrangement {
    var result = ProcessArrangement()
    result.rows = Dictionary(rows.map { ($0.pid, $0) }, uniquingKeysWith: { _, last in last })
    for row in exited where result.rows[row.pid] == nil {
        result.rows[row.pid] = row
        result.exited.insert(row.pid)
    }

    if !query.pinned.isEmpty {
        result.pinned = Set(result.rows.values.lazy.filter { query.pinned.contains($0.name) }.map(\.pid))
    }
    let pinned = result.pinned
    let included = result.rows.values.filter {
        pinned.contains($0.pid)
            || ((query.scope == .all || isActive($0)) && matches($0, filter: query.filter))
    }.map(\.pid)

    result.matchedCount = included.count - result.exited.intersection(included).count

    let order = SortOrder(rows: result.rows, column: query.sort, ascending: query.ascending)
    /// Pinned pids first, each group in sort order.
    func pinnedFirst(_ pids: [Int32]) -> [Int32] {
        guard !pinned.isEmpty else { return order.sorted(pids) }
        let (top, rest) = pids.reduce(into: ([Int32](), [Int32]())) {
            if pinned.contains($1) { $0.0.append($1) } else { $0.1.append($1) }
        }
        return order.sorted(top) + order.sorted(rest)
    }

    switch query.layout {
    case .flat:
        result.shape.roots = pinnedFirst(included)

    case .tree:
        var parent = effectiveParents(result.rows)
        // A pinned row moves to the top level with its subtree, unless it
        // already sits under another pinned row.
        for pid in pinned where !hasPinnedAncestor(pid, parent: parent, pinned: pinned) {
            parent[pid] = nil
        }
        // Shown = included rows plus every ancestor on their way to a root.
        var shown = Set<Int32>()
        for pid in included {
            var cur: Int32? = pid
            while let c = cur, shown.insert(c).inserted {
                cur = parent[c]
            }
        }
        result.shape.context = shown.subtracting(included)

        var children: [Int32: [Int32]] = [:]
        var roots: [Int32] = []
        for pid in shown {
            if let p = parent[pid] {
                children[p, default: []].append(pid)
            } else {
                roots.append(pid)
            }
        }
        result.shape.roots = pinnedFirst(roots)
        result.shape.children = children.mapValues(order.sorted)
    }
    return result
}

private func hasPinnedAncestor(_ pid: Int32, parent: [Int32: Int32], pinned: Set<Int32>) -> Bool {
    var cur = parent[pid]
    while let c = cur {
        if pinned.contains(c) { return true }
        cur = parent[c]
    }
    return false
}

/// Each row's parent within `rows`: its ppid when that process is present and
/// isn't the row itself. Cycles (pid 0 is its own parent) are cut.
func effectiveParents(_ rows: [Int32: ProcessRow]) -> [Int32: Int32] {
    var parent: [Int32: Int32] = [:]
    for (pid, row) in rows {
        if let pp = row.ppid, pp != pid, rows[pp] != nil {
            parent[pid] = pp
        }
    }
    // 1 = on the current walk, 2 = done.
    var state: [Int32: UInt8] = [:]
    for start in rows.keys where state[start] == nil {
        var path: [Int32] = []
        var cur = start
        while state[cur] == nil {
            state[cur] = 1
            path.append(cur)
            guard let p = parent[cur] else { break }
            if state[p] == 1 {
                parent[cur] = nil // closes a cycle: make `cur` a root
                break
            }
            cur = p
        }
        for pid in path { state[pid] = 2 }
    }
    return parent
}

/// Sorts pids by one column. Missing values always go last, whichever the
/// direction; ties break on PID so the order is stable from tick to tick.
struct SortOrder {
    private enum Key {
        case number(Double)
        case text(String)
    }

    private let keys: [Int32: Key]
    private let ascending: Bool

    init(rows: [Int32: ProcessRow], column: ProcessColumn, ascending: Bool) {
        self.ascending = ascending
        var keys: [Int32: Key] = [:]
        keys.reserveCapacity(rows.count)
        for (pid, row) in rows {
            if let key = Self.key(row, column) { keys[pid] = key }
        }
        self.keys = keys
    }

    func sorted(_ pids: [Int32]) -> [Int32] {
        pids.sorted(by: areInIncreasingOrder)
    }

    func areInIncreasingOrder(_ a: Int32, _ b: Int32) -> Bool {
        switch (keys[a], keys[b]) {
        case (nil, nil): return a < b
        case (nil, _): return false
        case (_, nil): return true
        case let (ka?, kb?):
            let order = Self.compare(ka, kb)
            if order == .orderedSame { return a < b }
            return ascending ? order == .orderedAscending : order == .orderedDescending
        }
    }

    private static func compare(_ a: Key, _ b: Key) -> ComparisonResult {
        switch (a, b) {
        case let (.number(x), .number(y)):
            x < y ? .orderedAscending : x > y ? .orderedDescending : .orderedSame
        case let (.text(x), .text(y)):
            x.compare(y, options: [.caseInsensitive, .numeric])
        case (.number, .text): .orderedAscending
        case (.text, .number): .orderedDescending
        }
    }

    private static func key(_ r: ProcessRow, _ column: ProcessColumn) -> Key? {
        func num<T: BinaryInteger>(_ v: T?) -> Key? { v.map { .number(Double($0)) } }
        func num(_ v: Double?) -> Key? { v.map { .number($0) } }
        // As shown, with one decimal: rows that all say 0.0 keep their place
        // instead of trading it over a few thousandths.
        func percent(_ v: Double?) -> Key? { v.map { .number(($0 * 10).rounded() / 10) } }
        switch column {
        case .name: return .text(r.name)
        case .pid: return num(r.pid)
        case .user: return r.user.map { .text($0) }
        // Only the states worth seeing get a key, so they sort first.
        case .status: return ProcessFormat.notableStatus(r.status).map { .text($0) }
        case .threads: return num(r.threads)
        case .cpu: return percent(r.cpuPct)
        case .cpuAvg: return percent(r.cpuAvgPct)
        case .history: return nil
        case .topTier: return percent(r.topTierCpuPct)
        case .cpuTime: return num(r.cpuTimeNs)
        case .footprint: return num(r.footprintBytes)
        case .diskIO: return num(diskPerSecond(r))
        case .wakeups: return num(r.wakeupsPerS)
        case .energy: return num(r.powerW)
        // By urgency, not by name.
        case .qos: return r.qos.map { .number(Double($0.rank)) }
        case .nice: return num(r.nice)
        case .demoted: return r.demoted.map { .number($0 ? 1 : 0) }
        }
    }
}

/// Read plus written bytes per second, or nil when neither is known.
public func diskPerSecond(_ r: ProcessRow) -> Double? {
    if r.diskReadPerS == nil, r.diskWrittenPerS == nil { return nil }
    return (r.diskReadPerS ?? 0) + (r.diskWrittenPerS ?? 0)
}

private extension Character {
    var isASCIIDigit: Bool { isASCII && isNumber }
}
