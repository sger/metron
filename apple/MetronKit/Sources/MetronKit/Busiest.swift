import Foundation

// Who uses the most: for the status bar, the graph's bubble, the tiles'
// popovers and the menu-bar panel. Pure.

/// Every process with one name, added up: a build's twelve `rustc`.
public struct BusyName: Sendable, Equatable {
    public var name: String
    public var count: Int
    public var cpuPct: Double
    /// The busiest of them.
    public var pid: Int32

    public init(name: String, count: Int, cpuPct: Double, pid: Int32) {
        (self.name, self.count, self.cpuPct, self.pid) = (name, count, cpuPct, pid)
    }

    /// `9.1 cores` from one core on, else `34%`.
    public var load: String {
        cpuPct >= 99.95 ? String(format: "%.1f cores", cpuPct / 100) : String(format: "%.0f%%", cpuPct)
    }
}

/// The names that used the most CPU, busiest first.
public func busiestNames(_ rows: [ProcessRow], limit: Int) -> [BusyName] {
    var names: [String: (count: Int, cpuPct: Double, top: Double, pid: Int32)] = [:]
    for row in rows {
        guard let cpu = row.cpuPct, cpu > 0 else { continue }
        var n = names[row.name] ?? (0, 0, -1, row.pid)
        n.count += 1
        n.cpuPct += cpu
        if cpu > n.top { (n.top, n.pid) = (cpu, row.pid) }
        names[row.name] = n
    }
    return largest(names, limit) { ($0.value.cpuPct, $0.key) }
        .map { BusyName(name: $0.key, count: $0.value.count, cpuPct: $0.value.cpuPct, pid: $0.value.pid) }
}

/// An app, or a process that belongs to none, with its CPU added up.
public struct BusyApp: Sendable, Equatable {
    public var name: String
    /// For the icon.
    public var path: String?
    public var count: Int
    public var cpuPct: Double
    /// Its row in the Apps layout.
    public var rowId: Int32
    /// Its busiest process, for the other layouts.
    public var pid: Int32
}

/// The apps that used the most CPU, busiest first.
public func busiestApps(_ snapshot: Snapshot, limit: Int) -> [BusyApp] {
    let apps = Dictionary(snapshot.apps.map { ($0.id, $0) }, uniquingKeysWith: { a, _ in a })
    var groups: [Int32: (app: BusyApp, top: Double)] = [:]
    for row in snapshot.processes {
        guard let cpu = row.cpuPct, cpu > 0 else { continue }
        let app = row.appId.flatMap { apps[$0] }
        let id = app?.rowId ?? row.pid
        var g = groups[id] ?? (
            BusyApp(name: app?.name ?? row.name, path: app?.path ?? row.path, count: 0, cpuPct: 0, rowId: id, pid: row.pid), -1
        )
        g.app.count += 1
        g.app.cpuPct += cpu
        if cpu > g.top { (g.top, g.app.pid) = (cpu, row.pid) }
        groups[id] = g
    }
    return largest(groups.values.map(\.app), limit) { ($0.cpuPct, $0.name) }
}

/// The processes with the largest `value`, largest first. Those without one,
/// or with none to speak of, are left out.
public func topProcesses(
    _ rows: [ProcessRow], limit: Int, by value: (ProcessRow) -> Double?
) -> [(row: ProcessRow, value: Double)] {
    let used = rows.compactMap { row in value(row).flatMap { $0 > 0 ? (row: row, value: $0) : nil } }
    return largest(used, limit) { ($0.value, $0.row.name) }
}

/// The first few of `items` by amount, equal ones by name, without sorting
/// them all.
private func largest<Items: Sequence>(
    _ items: Items, _ limit: Int, _ key: (Items.Element) -> (amount: Double, name: String)
) -> [Items.Element] {
    var best: [(item: Items.Element, key: (amount: Double, name: String))] = []
    for item in items {
        let key = key(item)
        let place = best.firstIndex { (key.amount, $0.key.name) > ($0.key.amount, key.name) } ?? best.count
        guard place < limit else { continue }
        best.insert((item, key), at: place)
        if best.count > limit { best.removeLast() }
    }
    return best.map(\.item)
}
