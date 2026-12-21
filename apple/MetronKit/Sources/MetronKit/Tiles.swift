import Foundation

// The tiles next to the graph: which there are, whose figure they show, and
// what they say about drives and batteries. Pure.

/// What View › Tiles can hide.
public enum TileKind: String, CaseIterable, Sendable {
    case cores, gpu, memory, network, disk, battery, power

    public var title: String {
        switch self {
        case .cores: "Cores"
        case .gpu: "GPU"
        case .memory: "Memory"
        case .network: "Network"
        case .disk: "Disk"
        case .battery: "Battery"
        case .power: "Power"
        }
    }
}

/// One tile.
public enum Tile: Hashable, Sendable {
    /// By `ClusterSample.clusterId`.
    case cluster(UInt32)
    case gpu, memory, network, disk, battery, power

    /// Figures per process that are only read while something shows them.
    public var needs: Extras {
        Extras(processGpu: self == .gpu, processNetwork: self == .network)
    }

    /// How much of this tile's figure a process is responsible for.
    public func share(of row: ProcessRow, in snapshot: Snapshot) -> Double? {
        switch self {
        case .cluster(let id):
            // macOS splits a process's CPU time by tier, not by cluster, and
            // only on chips with two tiers.
            guard snapshot.tiers.count == 2, let top = row.topTierCpuPct else { return row.cpuPct }
            let tier = snapshot.clusters.first { $0.clusterId == id }?.tier
            return tier == 0 ? top : row.cpuPct.map { max($0 - top, 0) }
        case .gpu: return row.gpuPct
        case .memory: return row.footprintBytes.map { Double($0) }
        case .network: return networkPerSecond(row)
        case .disk: return diskPerSecond(row)
        case .battery, .power: return row.powerW
        }
    }

    public func text(_ share: Double) -> String {
        switch self {
        case .cluster, .gpu: ProcessFormat.percent(share) + "%"
        case .memory: ProcessFormat.bytes(UInt64(share))
        case .network, .disk: ProcessFormat.bytesPerSecond(share)
        case .battery, .power: ProcessFormat.power(share)
        }
    }
}

extension DriveInfo {
    /// The drive's own word on its health, in one sentence.
    public var summary: String {
        guard let h = health else { return "Not reported by this drive" }
        return [
            h.warning ? "The drive reports a problem" : "Healthy",
            "\(h.usedPct)% of rated life used", "\(Self.size(h.writtenBytes)) written",
        ].joined(separator: " · ")
    }

    /// Drives count in powers of ten: `18.2 TB`, never split over two lines.
    static func size(_ bytes: UInt64) -> String {
        let tb = Double(bytes) / 1e12
        return tb >= 1 ? String(format: "%.1f\u{A0}TB", tb) : String(format: "%.0f\u{A0}GB", Double(bytes) / 1e9)
    }
}

extension BatteryInfo {
    /// Whether it is charging, in one sentence.
    public var summary: String {
        switch (state, pluggedIn) {
        case (.charging, _): "Charging"
        case (.discharging, true):
            // The charger is too weak for what the Mac needs right now.
            "Plugged in, but using " + (watts.map { "\($0) from the battery" } ?? "the battery")
        case (.discharging, false): "On battery"
        case (.idle, _): chargePct >= 99.5 ? "Full" : "Plugged in, not charging"
        }
    }

    /// Two words at most, for the tile.
    public var shortSummary: String {
        switch state {
        case .charging: "charging"
        case .discharging: pluggedIn ? "weak charger" : "in use"
        case .idle: chargePct >= 99.5 ? "full" : "plugged in"
        }
    }

    /// `2 h 41 m left`, `35 m until full`.
    public var timeLeft: String? {
        guard let minutesLeft, state != .idle else { return nil }
        return ProcessFormat.uptime(ms: UInt64(minutesLeft) * 60_000) + (state == .charging ? " until full" : " left")
    }

    /// Into or out of it, without a sign.
    public var watts: String? { powerW.map { String(format: "%.1f W", abs($0)) } }

    /// It needs a charger soon.
    public var isLow: Bool { chargePct <= 10 && state != .charging }
}
