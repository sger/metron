import Foundation
@testable import MetronKit

/// A process row with only the fields the pure logic reads.
func row(
    _ pid: Int32,
    parent: Int32? = nil,
    _ name: String = "proc",
    user: String? = "dev",
    cpu: Double? = 0,
    avg: Double? = nil,
    threads: UInt32? = nil,
    start: UInt64? = nil,
    status: ProcessStatus? = .running,
    path: String? = nil,
    topTier: Double? = nil,
    qos: QosClass? = nil,
    app: UInt64? = nil,
    script: String? = nil,
    memory: UInt64? = nil,
    gpu: Double? = nil
) -> ProcessRow {
    ProcessRow(
        pid: pid, ppid: parent, name: name, uid: nil, user: user, startTimeMs: start,
        path: path, appId: app, script: script, status: status, threads: threads, cpuPct: cpu, cpuAvgPct: avg ?? cpu,
        topTierCpuPct: topTier, cpuTimeNs: nil, topTierTimeNs: nil, qos: qos, footprintBytes: memory, gpuPct: gpu,
        diskRead: nil, diskWritten: nil, diskReadPerS: nil, diskWrittenPerS: nil,
        wakeups: nil, wakeupsPerS: nil, energyNj: nil, powerW: nil, nice: nil,
        demoted: nil, restricted: cpu == nil, failed: []
    )
}

/// A snapshot at `second` seconds after the epoch with two tiers.
func snapshot(
    second: UInt64,
    _ processes: [ProcessRow],
    cpu: Double = 10,
    tierLoad: [Double] = [20, 5],
    chipW: Double? = 3,
    pressure: UInt8? = 40
) -> Snapshot {
    let tiers = tierLoad.enumerated().map { i, load in
        TierInfo(
            index: UInt32(i), name: i == 0 ? "Super" : "Performance", coreCount: 5,
            clusterIds: [UInt32(i)], loadPct: load, freqMhz: nil, activePct: nil,
            maxFreqMhz: nil, capacityPct: nil
        )
    }
    return Snapshot(
        takenAtMs: second * 1000, intervalMs: 1000, chip: "Test", topologySource: .deviceTree,
        tiers: tiers, clusters: [], cores: [], powerStatus: .available, powerNote: nil,
        power: chipW.map { PowerInfo(cpuW: 0, cpuSource: .measured, cpuAgeMs: 0, gpuW: 0, aneW: 0, ramW: 0, chipW: $0, systemW: nil) },
        gpu: nil, temps: nil, fans: [],
        memory: pressure.map { MemoryInfo(ramTotal: 0, ramUsed: 0, swapTotal: 0, swapUsed: 0, pressurePct: $0) },
        processes: processes, cpuUserPct: cpu, cpuSystemPct: 0, cpuTotalPct: cpu,
        processCount: UInt32(processes.count), threadCount: 0, restrictedCount: 0,
        loadAvg: nil, bootTimeMs: nil
    )
}
