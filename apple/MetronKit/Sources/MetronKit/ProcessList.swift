import Foundation

// Pure arranging logic for the process grid: scope, filter, tree and sort.
// No AppKit here, so `swift test` covers it.

/// All processes, or only those that used CPU recently.
public enum ProcessScope: String, CaseIterable, Sendable {
    case all
    case active
}

/// Parent/child tree, one row per app, or one flat list.
public enum ProcessLayout: String, CaseIterable, Sendable {
    case tree
    case apps
    case flat
}

/// The process grid's columns, in their default order.
public enum ProcessColumn: String, CaseIterable, Sendable {
    case name, pid, user, status, threads, cpu, cpuAvg, history, topTier, gpu, cpuTime, footprint, neural
    case diskIO, network, wakeups, energy, qos, nice, demoted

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
        case .gpu: "GPU %"
        case .cpuTime: "CPU time"
        case .footprint: "Memory"
        case .neural: "Neural mem"
        case .diskIO: "Disk I/O"
        case .network: "Network"
        case .wakeups: "Wakeups"
        case .energy: "Energy"
        case .qos: "QoS"
        case .nice: "Nice"
        case .demoted: "Background"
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
        case .gpu:
            "Share of the time the GPU worked for it, over the last tick."
        case .neural:
            "Memory it uses for the Neural Engine."
        case .network:
            "Bytes received and sent per second, without traffic inside this Mac. "
                + "macOS only tells this for your own processes."
        case .energy:
            "Average power over the last tick, from macOS's per-process energy counter."
        case .qos:
            "How urgent macOS considers the work: the class that used the most CPU "
                + "this tick, or over the process's life when it is idle."
        case .demoted:
            "Kept off the \(topTier ?? "fastest") cores, with slower disk and network access. "
                + "It asked for that, or Background Mode is on."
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

/// Sets of columns to choose from, in the header's menu.
public enum ColumnPreset: String, CaseIterable, Sendable {
    /// What a new user sees.
    case essential
    case cpu
    case memoryAndDisk
    case everything

    public var title: String {
        switch self {
        case .essential: "Essential"
        case .cpu: "CPU"
        case .memoryAndDisk: "Memory & Disk"
        case .everything: "Everything"
        }
    }

    public var columns: Set<ProcessColumn> {
        switch self {
        case .essential: [.name, .cpu, .history, .topTier, .gpu, .footprint, .network, .energy]
        case .cpu:
            [.name, .pid, .threads, .cpu, .cpuAvg, .history, .topTier, .cpuTime, .wakeups, .energy, .qos, .nice, .demoted]
        case .memoryAndDisk: [.name, .pid, .user, .cpu, .footprint, .neural, .diskIO, .network]
        case .everything: Set(ProcessColumn.allCases)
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

/// An app's row in the Apps layout.
public struct AppGroup: Equatable, Sendable {
    /// Its running processes.
    public var count: Int
    /// All of them are listed below it, none is hidden by the scope or filter.
    public var isWhole = true
    /// Everything that runs from inside its bundle is paused.
    public var isPaused = false
}

/// What stands in a row's Name cell.
public struct RowTitle: Equatable, Sendable {
    public var name: String
    /// How many processes its figures add up: `12` for an app, `Σ 5` when
    /// five more are added in.
    public var badge: String?
    /// The script an interpreter runs, or that it is paused.
    public var detail: String?
    /// It stands still until something resumes it.
    public var isPaused = false
    /// All of it in words, for VoiceOver.
    public var spoken: String
}

/// What the grid shows: an ordered forest of pids. In the Apps layout an
/// app's row has a negative one (`AppInfo.rowId`).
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
    /// The apps, by the pid of their row.
    public internal(set) var groups: [Int32: AppGroup] = [:]
    /// Closed rows of the tree with everything below them added in, and the
    /// processes that are below.
    public internal(set) var totals: [Int32: (row: ProcessRow, below: [Int32])] = [:]
    /// Only matches are shown, so their parents are open.
    public internal(set) var isFiltered = false
    /// The matching processes added up, while filtering.
    public internal(set) var matched: ProcessTotals?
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

    /// The row as the grid shows it: with totals when it is closed.
    public func shown(_ pid: Int32) -> ProcessRow? {
        totals[pid]?.row ?? rows[pid]
    }

    /// The processes whose figures the row shows: its own, and those below
    /// it when it is closed.
    public func processes(in pid: Int32) -> [ProcessRow] {
        ([pid] + (totals[pid]?.below ?? [])).compactMap { rows[$0] }
    }

    public func title(of pid: Int32) -> RowTitle {
        guard let row = rows[pid] else { return RowTitle(name: "", spoken: "") }
        func processes(_ n: Int) -> String { n == 1 ? "1 process" : "\(n) processes" }
        var title = RowTitle(name: row.name, detail: row.script, spoken: row.name)
        if let script = row.script { title.spoken += ", \(script)" }
        if let app = groups[pid] {
            title.badge = String(app.count)
            title.spoken += ", \(processes(app.count))"
        } else if let below = totals[pid]?.below.count {
            title.badge = "Σ \(below)"
            title.spoken += ", and \(processes(below)) below it"
        }
        if groups[pid]?.isPaused ?? (row.status == .stopped), !exited.contains(pid) {
            title.isPaused = true
            title.detail = (["Paused"] + [row.script].compactMap(\.self)).joined(separator: " · ")
            title.spoken += ", paused"
        }
        return title
    }

    /// Why a row's figures are more than one process's, for its tooltip.
    public func totalsNote(for pid: Int32) -> String? {
        let what: String
        if let app = groups[pid] {
            what = "\(app.count) processes added up."
        } else if let below = totals[pid]?.below.count {
            what = "Closed: \(below) processes below it are added in."
        } else {
            return nil
        }
        return what + " Memory they share counts more than once."
    }

    /// This tick's rows in the places they had in `old`, for as long as the
    /// user holds the order. New ones go to the end.
    public func holdingOrder(of old: ProcessArrangement) -> ProcessArrangement {
        var place: [Int32: Int] = [:]
        for list in [old.shape.roots] + old.shape.children.values {
            for (i, pid) in list.enumerated() { place[pid] = i }
        }
        func held(_ pids: [Int32]) -> [Int32] {
            pids.filter { place[$0] != nil }.sorted { place[$0]! < place[$1]! } + pids.filter { place[$0] == nil }
        }
        var result = self
        result.shape.roots = held(shape.roots)
        result.shape.children = shape.children.mapValues(held)
        return result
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
/// A paused process does, or it would vanish from the list soon after the
/// user paused it.
///
/// Many idle helpers wake for a moment every few seconds. Counting any CPU at
/// all made 40 of them a second flick in and out of the list, which was half
/// of the app's own CPU use.
public func isActive(_ row: ProcessRow) -> Bool {
    (row.cpuPct ?? 0) >= 1 || (row.cpuAvgPct ?? 0) >= 0.1 || row.status == .stopped && !row.restricted
}

/// Arranges `rows` for the grid. `exited` are last rows of processes that are
/// gone (see `RowLinger`); they follow the scope, filter and sort like any
/// other, but a running process with the same pid wins. `collapsed` are the
/// rows of the tree the user closed: they count for everything below them.
public func arrange(
    _ rows: [ProcessRow], exited: [ProcessRow] = [], apps: [AppInfo] = [], query: ProcessQuery,
    collapsed: Set<Int32> = []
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
    let filter = ProcessFilter(query.filter)
    result.isFiltered = !filter.isEmpty
    let appNames = filter.isEmpty ? [:] : Dictionary(apps.map { ($0.id, $0.name) }, uniquingKeysWith: { a, _ in a })
    let included = result.rows.values.filter { row in
        pinned.contains(row.pid)
            || ((query.scope == .all || isActive(row))
                && (filter.isEmpty || filter.matches(row, app: row.appId.flatMap { appNames[$0] })))
    }.map(\.pid)

    result.matchedCount = included.count - result.exited.intersection(included).count
    if result.isFiltered {
        var matched = ProcessTotals()
        for pid in included where !result.exited.contains(pid) { matched.add(result.rows[pid]!) }
        result.matched = matched
    }

    var roots: [Int32] = []
    var children: [Int32: [Int32]] = [:]
    switch query.layout {
    case .flat:
        roots = included

    case .apps:
        (roots, children) = groupByApp(&result, included: included, apps: apps, pinnedNames: query.pinned)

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
        for pid in shown {
            if let p = parent[pid] {
                children[p, default: []].append(pid)
            } else {
                roots.append(pid)
            }
        }
        // While filtering every parent is open.
        if !result.isFiltered, !collapsed.isEmpty {
            addUp(collapsed.filter { children[$0] != nil }, parent: parent, in: &result)
        }
    }

    let order = SortOrder(
        rows: result.rows, totals: result.totals, column: query.sort, ascending: query.ascending
    )
    // Pinned rows first, each group in sort order.
    result.shape.roots = order.sorted(roots.filter(result.pinned.contains))
        + order.sorted(roots.filter { !result.pinned.contains($0) })
    result.shape.children = children.mapValues(order.sorted)
    return result
}

/// One root per app with its processes below it. A process alone in its app,
/// or in none, stands for itself, and so does a pinned one.
private func groupByApp(
    _ result: inout ProcessArrangement, included: [Int32], apps: [AppInfo], pinnedNames: Set<String>
) -> (roots: [Int32], children: [Int32: [Int32]]) {
    var members: [UInt64: (totals: ProcessTotals, user: String?, listed: Int)] = [:]
    var bundles: [UInt64: String] = [:]
    for app in apps { bundles[app.id] = app.path.map { $0 + "/" } }
    // Whether an app is paused; nil until a process of its bundle is found.
    var paused: [UInt64: Bool] = [:]
    for (pid, row) in result.rows where !result.exited.contains(pid) {
        guard let app = row.appId else { continue }
        var m = members[app] ?? (ProcessTotals(), row.user, 0)
        m.totals.add(row)
        if m.user != row.user { m.user = nil }
        members[app] = m
        // Comparing paths is slow, and nearly always nothing is paused.
        if row.status == .stopped, paused[app] == nil, let bundle = bundles[app], row.path?.hasPrefix(bundle) == true {
            paused[app] = result.rows.values.allSatisfy {
                $0.appId != app || $0.status == .stopped || result.exited.contains($0.pid)
                    || $0.path?.hasPrefix(bundle) != true
            }
        }
    }
    // Every app keeps its row, listed or not: until the next new order the
    // grid may still show it.
    var rowOf: [UInt64: Int32] = [:]
    for app in apps {
        guard let m = members[app.id] else { continue }
        result.rows[app.rowId] = app.row(m.totals, user: m.user)
        result.groups[app.rowId] = AppGroup(count: m.totals.count, isPaused: paused[app.id] == true)
        if m.totals.count > 1 { rowOf[app.id] = app.rowId }
        if pinnedNames.contains(app.name) { result.pinned.insert(app.rowId) }
    }

    var roots: [Int32] = []
    var children: [Int32: [Int32]] = [:]
    for pid in included {
        guard let app = result.rows[pid]?.appId, let group = rowOf[app] else {
            roots.append(pid)
            continue
        }
        if !result.exited.contains(pid) { members[app]?.listed += 1 }
        if result.pinned.contains(pid), !result.pinned.contains(group) {
            roots.append(pid)
        } else {
            children[group, default: []].append(pid)
        }
    }
    for (app, group) in rowOf {
        if children[group] != nil || result.pinned.contains(group) { roots.append(group) }
        if let m = members[app] { result.groups[group]?.isWhole = m.listed == m.totals.count }
    }
    return (roots, children)
}

/// Adds everything below each of `closed` to it, whatever the scope shows.
private func addUp(_ closed: Set<Int32>, parent: [Int32: Int32], in result: inout ProcessArrangement) {
    var below: [Int32: [Int32]] = [:]
    for (pid, p) in parent where !result.exited.contains(pid) { below[p, default: []].append(pid) }
    for pid in closed {
        guard let row = result.rows[pid] else { continue }
        var totals = ProcessTotals()
        totals.add(row)
        var added: [Int32] = []
        var left = below[pid] ?? []
        while let next = left.popLast() {
            if let row = result.rows[next] {
                totals.add(row)
                added.append(next)
            }
            left += below[next] ?? []
        }
        if !added.isEmpty { result.totals[pid] = (totals.row(on: row), added) }
    }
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

    init(
        rows: [Int32: ProcessRow], totals: [Int32: (row: ProcessRow, below: [Int32])] = [:],
        column: ProcessColumn, ascending: Bool
    ) {
        self.ascending = ascending
        var keys: [Int32: Key] = [:]
        keys.reserveCapacity(rows.count)
        for (pid, row) in rows {
            if let key = Self.key(totals[pid]?.row ?? row, column) { keys[pid] = key }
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
        case .gpu: return percent(r.gpuPct)
        case .cpuTime: return num(r.cpuTimeNs)
        case .footprint: return num(r.footprintBytes)
        case .neural: return num(r.neuralBytes)
        case .diskIO: return num(diskPerSecond(r))
        case .network: return num(networkPerSecond(r))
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

/// Received plus sent bytes per second, or nil when neither is known.
public func networkPerSecond(_ r: ProcessRow) -> Double? {
    if r.netInPerS == nil, r.netOutPerS == nil { return nil }
    return (r.netInPerS ?? 0) + (r.netOutPerS ?? 0)
}
