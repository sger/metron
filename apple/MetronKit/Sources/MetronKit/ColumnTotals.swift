import Foundation

/// The figure above a column's name.
public struct ColumnTotal: Equatable, Sendable {
    public let text: String
    /// What was added up, for the tooltip.
    public let note: String
}

/// What the whole Mac uses, in the units of the columns: from the Mac's own
/// counters, because macOS hides some processes' figures. While something is
/// searched, `matched` is what the found processes use instead. A figure
/// that isn't known, or that would say nothing, has no entry. Above the names
/// stands how many processes there are, and how many of them are `listed`.
public func columnTotals(_ s: Snapshot, listed: Int, matched: ProcessTotals?) -> [ProcessColumn: ColumnTotal] {
    var result: [ProcessColumn: ColumnTotal] = [:]
    func add(_ column: ProcessColumn, _ text: String?, _ note: String) {
        if let text { result[column] = ColumnTotal(text: text, note: note) }
    }
    func percent(_ v: Double) -> String { String(format: "%.0f%%", v) }
    func sum(_ a: Double?, _ b: Double?) -> Double? { a == nil && b == nil ? nil : (a ?? 0) + (b ?? 0) }

    let all = Int(s.processCount)
    let count = listed == all ? "\(all) processes" : "\(listed) of \(all) processes"
    add(
        .name, matched.map { "\($0.count) found" } ?? count,
        matched == nil && listed != all
            ? "The active ones, of all processes on this Mac. “All” in the toolbar lists every one."
            : "\(all) processes run on this Mac."
    )

    if let m = matched {
        let found = m.count == 1 ? "The process found." : "The \(m.count) processes found, added up."
        add(.cpu, m.cpuPct.map(percent), found)
        add(.topTier, m.topTierCpuPct.map(percent), found)
        add(.gpu, m.gpuPct.map(percent), found)
        add(
            .footprint, m.footprintBytes.map(ProcessFormat.bytes),
            m.count == 1 ? found : found + " Memory they share counts more than once."
        )
        add(.network, sum(m.netInPerS, m.netOutPerS).map(ProcessFormat.bytesPerSecond), found)
        add(.diskIO, sum(m.diskReadPerS, m.diskWrittenPerS).map(ProcessFormat.bytesPerSecond), found)
        add(.energy, m.powerW.map(ProcessFormat.power), found)
        return result
    }

    let less = " The rows can add up to less, because macOS hides the figures of other users' processes."
    func busy(_ load: Double, of cores: Int, _ name: String) -> String {
        "This Mac: \(String(format: "%.1f", load * Double(cores) / 100)) of \(cores) \(name)cores busy."
    }
    let cores = s.tiers.reduce(0) { $0 + Int($1.coreCount) }
    if cores > 0 {
        add(.cpu, percent(s.cpuTotalPct * Double(cores)), busy(s.cpuTotalPct, of: cores, "") + less)
    }
    // Only with two tiers does macOS say what ran where.
    if s.tiers.count == 2, let top = s.tiers.min(by: { $0.index < $1.index }) {
        let count = Int(top.coreCount)
        add(.topTier, percent(top.loadPct * Double(count)), busy(top.loadPct, of: count, top.name + " ") + less)
    }
    add(.gpu, (s.gpu?.activePct).map(percent), "This Mac: the share of the time the GPU was busy.")
    if let memory = s.memory {
        add(
            .footprint, ProcessFormat.bytes(memory.ramUsed),
            "This Mac: memory in use, of \(ProcessFormat.bytes(memory.ramTotal))." + less
        )
    }
    if let n = s.network {
        add(
            .network, ProcessFormat.bytesPerSecond(n.inPerS + n.outPerS),
            "This Mac: received and sent." + less
        )
    }
    if let d = s.disk {
        add(
            .diskIO, ProcessFormat.bytesPerSecond(d.readPerS + d.writtenPerS),
            "This Mac: read from and written to its drives." + less
        )
    }
    add(.energy, (s.power?.chipW).map(ProcessFormat.power), "This Mac's whole chip: CPU, GPU, Neural Engine and memory.")
    return result
}
