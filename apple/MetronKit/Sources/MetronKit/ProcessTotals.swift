/// The figures of several processes added up: an app's, or those below a
/// closed row of the tree. A figure that no process has stays nil.
public struct ProcessTotals: Sendable, Equatable {
    public private(set) var count = 0
    public private(set) var cpuPct: Double?
    public private(set) var footprintBytes: UInt64?
    private var cpuAvgPct: Double?
    private(set) var topTierCpuPct: Double?
    private var cpuTimeNs: UInt64?
    private var topTierTimeNs: UInt64?
    private var threads: UInt32?
    private var neuralBytes: UInt64?
    private(set) var gpuPct: Double?
    private(set) var netInPerS: Double?
    private(set) var netOutPerS: Double?
    private var diskRead: UInt64?
    private var diskWritten: UInt64?
    private(set) var diskReadPerS: Double?
    private(set) var diskWrittenPerS: Double?
    private var wakeups: UInt64?
    private var wakeupsPerS: Double?
    private var energyNj: UInt64?
    private(set) var powerW: Double?

    public init() {}

    public mutating func add(_ r: ProcessRow) {
        func add<T: AdditiveArithmetic>(_ value: T?, to sum: inout T?) {
            if let value { sum = (sum ?? .zero) + value }
        }
        count += 1
        add(r.cpuPct, to: &cpuPct)
        add(r.cpuAvgPct, to: &cpuAvgPct)
        add(r.topTierCpuPct, to: &topTierCpuPct)
        add(r.cpuTimeNs, to: &cpuTimeNs)
        add(r.topTierTimeNs, to: &topTierTimeNs)
        add(r.threads, to: &threads)
        add(r.footprintBytes, to: &footprintBytes)
        add(r.neuralBytes, to: &neuralBytes)
        add(r.gpuPct, to: &gpuPct)
        add(r.netInPerS, to: &netInPerS)
        add(r.netOutPerS, to: &netOutPerS)
        add(r.diskRead, to: &diskRead)
        add(r.diskWritten, to: &diskWritten)
        add(r.diskReadPerS, to: &diskReadPerS)
        add(r.diskWrittenPerS, to: &diskWrittenPerS)
        add(r.wakeups, to: &wakeups)
        add(r.wakeupsPerS, to: &wakeupsPerS)
        add(r.energyNj, to: &energyNj)
        add(r.powerW, to: &powerW)
    }

    /// `base` with these figures instead of its own.
    public func row(on base: ProcessRow) -> ProcessRow {
        var r = base
        r.cpuPct = cpuPct
        r.cpuAvgPct = cpuAvgPct
        r.topTierCpuPct = topTierCpuPct
        r.cpuTimeNs = cpuTimeNs
        r.topTierTimeNs = topTierTimeNs
        r.threads = threads
        r.footprintBytes = footprintBytes
        r.neuralBytes = neuralBytes
        r.gpuPct = gpuPct
        r.netInPerS = netInPerS
        r.netOutPerS = netOutPerS
        r.diskRead = diskRead
        r.diskWritten = diskWritten
        r.diskReadPerS = diskReadPerS
        r.diskWrittenPerS = diskWrittenPerS
        r.wakeups = wakeups
        r.wakeupsPerS = wakeupsPerS
        r.energyNj = energyNj
        r.powerW = powerW
        return r
    }
}

extension AppInfo {
    /// The pid the app's own row goes by. Real ones are never negative.
    public var rowId: Int32 { Self.rowId(id) }

    static func rowId(_ id: UInt64) -> Int32 { -Int32(id % UInt64(Int32.max)) - 1 }

    /// The app's row: its processes added up.
    func row(_ totals: ProcessTotals, user: String?) -> ProcessRow {
        totals.row(on: ProcessRow(
            pid: rowId, ppid: nil, name: name, uid: nil, user: user, startTimeMs: nil, path: path, appId: id,
            status: nil, threads: nil, cpuPct: nil, cpuAvgPct: nil, topTierCpuPct: nil, cpuTimeNs: nil,
            topTierTimeNs: nil, qos: nil, footprintBytes: nil, diskRead: nil, diskWritten: nil,
            diskReadPerS: nil, diskWrittenPerS: nil, wakeups: nil, wakeupsPerS: nil, energyNj: nil,
            powerW: nil, nice: nil, demoted: nil, restricted: totals.cpuPct == nil, failed: []
        ))
    }
}
