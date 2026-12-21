import Foundation

// Cell text for the process grid. The formats match `metron top`, so the app
// and the CLI can be compared number for number.

public enum ProcessFormat {
    public static let missing = "—"

    /// The text for one cell; `missing` when the value couldn't be read.
    public static func text(_ column: ProcessColumn, _ r: ProcessRow) -> String {
        switch column {
        case .name: r.name
        case .pid: String(r.pid)
        case .user: r.user ?? r.uid.map(String.init) ?? missing
        case .status: notableStatus(r.status) ?? ""
        case .threads: r.threads.map(String.init) ?? missing
        case .cpu: r.cpuPct.map(percent) ?? missing
        case .cpuAvg: r.cpuAvgPct.map(percent) ?? missing
        case .history: ""
        case .topTier: r.topTierCpuPct.map(percent) ?? missing
        case .gpu: r.gpuPct.map(percent) ?? missing
        case .cpuTime: r.cpuTimeNs.map(cpuTime) ?? missing
        case .footprint: r.footprintBytes.map(bytes) ?? missing
        case .neural: r.neuralBytes.map { $0 == 0 ? "" : bytes($0) } ?? missing
        case .diskIO: diskPerSecond(r).map(bytesPerSecond) ?? missing
        case .network: networkPerSecond(r).map(bytesPerSecond) ?? missing
        case .wakeups: r.wakeupsPerS.map { String(Int($0.rounded())) } ?? missing
        case .energy: r.powerW.map(power) ?? missing
        case .qos: r.qos?.name ?? missing
        case .nice: r.nice.map(String.init) ?? missing
        case .demoted: r.demoted.map { $0 ? "Yes" : "" } ?? missing
        }
    }

    /// A figure that is zero as shown, or missing: the grid greys it out, so
    /// the others stand out.
    public static func isNothing(_ text: String) -> Bool {
        ["0", "0.0", "0 mW", "0 B", "0:00.00", missing].contains(text)
    }

    /// Hover text with detail the cell leaves out, if any.
    public static func tooltip(_ column: ProcessColumn, _ r: ProcessRow) -> String? {
        switch column {
        case .name:
            guard r.restricted else { return nil }
            let failed = r.failed.map { "\(source($0.source)) (errno \($0.errno))" }
            return "Restricted: macOS refused \(failed.joined(separator: ", ")). "
                + "Reading these needs root."
        case .diskIO:
            guard diskPerSecond(r) != nil else { return nil }
            let read = r.diskReadPerS.map(bytesPerSecond) ?? missing
            let written = r.diskWrittenPerS.map(bytesPerSecond) ?? missing
            return "Read \(read) · Written \(written)"
        case .network:
            guard networkPerSecond(r) != nil else { return nil }
            let received = r.netInPerS.map(bytesPerSecond) ?? missing
            let sent = r.netOutPerS.map(bytesPerSecond) ?? missing
            return "Received \(received) · Sent \(sent)"
        case .energy:
            return r.energyNj.map { String(format: "%.1f J since launch", Double($0) / 1e9) }
        case .status:
            switch r.status {
            case .stopped: return "It stands still: paused here, or stopped by a signal or a debugger"
            case .zombie: return "Exited; waiting for its parent to collect its exit status"
            default: return nil
            }
        default:
            return nil
        }
    }

    /// Every state by name, for the inspector.
    public static func status(_ s: ProcessStatus?) -> String {
        switch s {
        case .idle: "Starting"
        case .running: "Running"
        case .sleeping: "Sleeping"
        case .stopped: "Paused"
        case .zombie: "Zombie"
        case nil: missing
        }
    }

    /// The grid shows only these: macOS calls nearly every process
    /// "running", so the others say nothing.
    public static func notableStatus(_ s: ProcessStatus?) -> String? {
        switch s {
        case .stopped: "Paused"
        case .zombie: "Zombie"
        default: nil
        }
    }

    /// `3.21 2.90 2.55`, as `uptime` prints it.
    public static func loadAverage(_ l: LoadAverage) -> String {
        String(format: "%.2f %.2f %.2f", l.one, l.five, l.fifteen)
    }

    /// The two largest units: `5 d 1 h`, `3 h 12 m`, `4 m`. Same as `metron top`.
    public static func uptime(ms: UInt64) -> String {
        let m = ms / 60_000
        let (d, h, min) = (m / 1440, m / 60 % 24, m % 60)
        if d > 0 { return "\(d) d \(h) h" }
        if h > 0 { return "\(h) h \(min) m" }
        return "\(min) m"
    }

    public static func percent(_ v: Double) -> String {
        String(format: "%.1f", v)
    }

    /// `m:ss.cc`, or `h:mm:ss.cc` from one hour, as Activity Monitor shows it.
    public static func cpuTime(_ ns: UInt64) -> String {
        let cs = ns / 10_000_000
        let (h, m, s, c) = (cs / 360_000, cs % 360_000 / 6_000, cs % 6_000 / 100, cs % 100)
        let tail = String(format: "%02llu.%02llu", s, c)
        return h > 0 ? String(format: "%llu:%02llu:", h, m) + tail : "\(m):" + tail
    }

    /// Binary units labelled KB/MB/GB, as Activity Monitor labels them.
    public static func bytes(_ b: UInt64) -> String {
        let units = ["B", "KB", "MB", "GB", "TB"]
        var v = Double(b)
        var unit = 0
        while v >= 1024, unit < units.count - 1 {
            v /= 1024
            unit += 1
        }
        return unit == 0 ? "\(b) B" : String(format: "%.1f %@", v, units[unit])
    }

    public static func bytesPerSecond(_ v: Double) -> String {
        v < 0.5 ? "0" : bytes(UInt64(v.rounded())) + "/s"
    }

    /// Short, for the tiles: `39 KB/s`, `1.4 MB/s`, `120 MB/s`.
    public static func rate(_ v: Double) -> String {
        var v = v / 1024
        var unit = 0
        let units = ["KB", "MB", "GB"]
        while v >= 999.5, unit < units.count - 1 {
            v /= 1024
            unit += 1
        }
        return String(format: unit > 0 && v < 9.95 ? "%.1f %@/s" : "%.0f %@/s", v, units[unit])
    }

    /// A command line as you would type it: arguments with spaces and other
    /// special characters in quotes.
    public static func commandLine(_ arguments: [String]) -> String {
        let plain = CharacterSet(charactersIn: "@%+=:,./-_").union(.alphanumerics)
        return arguments.map { argument in
            if !argument.isEmpty, argument.unicodeScalars.allSatisfy(plain.contains) { return argument }
            return "'" + argument.replacing("'", with: "'\\''") + "'"
        }.joined(separator: " ")
    }

    /// Milliwatts below 1 W, watts above.
    public static func power(_ w: Double) -> String {
        w < 1 ? String(format: "%.0f mW", w * 1000) : String(format: "%.2f W", w)
    }

    /// The share of the process's CPU time spent on the fastest tier, 0–1.
    public static func topTierShare(_ r: ProcessRow) -> Double? {
        guard let top = r.topTierTimeNs, let total = r.cpuTimeNs, total > 0 else { return nil }
        return min(Double(top) / Double(total), 1)
    }

    /// CPU watts for the tiles: "6.7 W", "≈6.7 W" when macOS doesn't expose
    /// the counter and the figure is an estimate, "—" when it is missing.
    public static func cpuWatts(_ p: PowerInfo) -> String {
        guard let w = p.cpuW else { return missing }
        let text = String(format: w < 10 ? "%.1f W" : "%.0f W", w)
        return p.cpuSource == .estimated ? "≈" + text : text
    }

    /// Why the CPU watts need care, or nil when they are a fresh measurement.
    public static func cpuPowerNote(_ p: PowerInfo) -> String? {
        var parts: [String] = []
        if p.cpuSource == .estimated {
            parts.append("CPU power is an estimate on this Mac: macOS hides its energy counter. "
                + "It can read up to about 1.5 W high at light load.")
        }
        if p.cpuW == nil {
            parts.append("The CPU energy counter reads zero while cores are busy, so it is missing or frozen.")
        }
        if p.cpuAgeMs >= staleMs {
            parts.append("The last new CPU power reading is \(p.cpuAgeMs / 1000) s old.")
        }
        return parts.isEmpty ? nil : parts.joined(separator: " ")
    }

    /// A live power figure changes every tick, so one this old is stuck.
    static let staleMs: UInt64 = 3000

    static func source(_ s: FieldSource) -> String {
        switch s {
        case .bsdInfo: "BSD info"
        case .taskInfo: "task info"
        case .rusage: "resource usage"
        case .darwinBg: "background flag"
        }
    }
}

extension QosClass {
    public var name: String {
        switch self {
        case .userInteractive: "Interactive"
        case .userInitiated: "Initiated"
        case .default: "Default"
        case .utility: "Utility"
        case .background: "Background"
        case .maintenance: "Maintenance"
        case .unspecified: "Unspecified"
        }
    }

    /// 0 is the most urgent; "Unspecified" goes last.
    public var rank: Int {
        switch self {
        case .userInteractive: 0
        case .userInitiated: 1
        case .default: 2
        case .utility: 3
        case .background: 4
        case .maintenance: 5
        case .unspecified: 6
        }
    }
}
