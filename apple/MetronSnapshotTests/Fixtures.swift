import Foundation
import MetronKit

/// Made-up data for the pictures: an invented Mac, user and processes, at a
/// fixed time. Nothing here comes from a real machine.
enum Fixture {
    /// 15 Jan 2026, 10:00:00 UTC: the last tick.
    static let now = Date(timeIntervalSince1970: 1_768_471_200)
    static let nowMs = UInt64(1_768_471_200_000)
    /// A full graph.
    static let ticks = 300

    static let topology = Topology(
        chip: "Apple M5 Pro",
        tiers: [
            Tier(index: 0, name: "Super", coreCount: 5, l2CacheBytes: 16 << 20, clusterType: "P", clusterIds: [2]),
            Tier(index: 1, name: "Performance", coreCount: 10, l2CacheBytes: 8 << 20, clusterType: "M", clusterIds: [0, 1]),
        ],
        cpus: (0..<15).map { CpuInfo(logicalId: $0, tier: $0 >= 10 ? 0 : 1, clusterId: $0 / 5) },
        source: .deviceTree, note: nil
    )

    /// When syncd spikes, for the graph and Insights.
    static let spikeSecond = 250

    // MARK: Processes

    static let renderer: Int32 = 2140
    static let compiler: Int32 = 3311
    static let windowServer: Int32 = 160

    /// A process that runs for the whole scenario.
    private struct Proc {
        var pid: Int32
        var parent: Int32
        var name: String
        var user = "alex"
        /// Average CPU %, or nil for a process macOS hides from us.
        var cpu: Double?
        var path: String?
        var threads: UInt32 = 8
        var megabytes: UInt64 = 60
        var superShare = 0.5
        var qos = QosClass.default
        var status = ProcessStatus.running
        var nice: Int32 = 0
        /// Seconds before the first tick.
        var age: UInt64 = 86_400
        /// The app it belongs to, an id of `apps`.
        var app: UInt64?
        var script: String?
        var gpu: Double = 0
        /// KB/s received; a tenth of it is sent.
        var network: Double = 0
    }

    /// Quill started the shell and everything in it.
    static let apps = [
        AppInfo(id: 50, name: "Orbit", path: "/Applications/Orbit.app"),
        AppInfo(id: 60, name: "Quill", path: "/Applications/Quill.app"),
    ]
    static let orbit = apps[0].rowId, quill = apps[1].rowId

    private static func app(_ name: String, _ helper: String? = nil) -> String {
        "/Applications/\(name).app/Contents/MacOS/\(helper ?? name)"
    }

    private static let procs: [Proc] = [
        Proc(pid: 1, parent: 0, name: "launchd", user: "root", path: "/sbin/launchd"),
        Proc(pid: 160, parent: 1, name: "WindowServer", user: "_windowserver", path: "/System/Library/WindowServer"),
        Proc(pid: 212, parent: 1, name: "indexerd", user: "root", path: "/usr/libexec/indexerd"),
        Proc(pid: 940, parent: 1, name: "syncd", cpu: 1.2, path: "/usr/libexec/syncd", threads: 4,
             megabytes: 22, superShare: 0, qos: .background, nice: 5, network: 310),
        Proc(pid: 2101, parent: 1, name: "Orbit", cpu: 14, path: app("Orbit"), threads: 42,
             megabytes: 612, superShare: 0.7, qos: .userInteractive, app: 50, network: 42),
        Proc(pid: 2138, parent: 2101, name: "Orbit Helper (GPU)", cpu: 9, path: app("Orbit", "Orbit Helper"),
             threads: 18, megabytes: 240, superShare: 0.8, qos: .userInteractive, app: 50, gpu: 17),
        Proc(pid: renderer, parent: 2101, name: "Orbit Helper (Renderer)", cpu: 46, path: app("Orbit", "Orbit Helper"),
             threads: 24, megabytes: 918, superShare: 0.9, qos: .userInitiated, app: 50),
        Proc(pid: 2155, parent: 2101, name: "Orbit Helper (Renderer)", cpu: 0, path: app("Orbit", "Orbit Helper"),
             threads: 16, megabytes: 130, qos: .utility, app: 50),
        Proc(pid: 3010, parent: 1, name: "Quill", cpu: 6, path: app("Quill"), threads: 31,
             megabytes: 488, superShare: 0.6, qos: .userInteractive, app: 60, gpu: 2.5),
        Proc(pid: 3200, parent: 3010, name: "shell", cpu: 0, path: "/bin/shell", threads: 1, megabytes: 6, app: 60),
        Proc(pid: 3305, parent: 3200, name: "build", cpu: 3, path: "/usr/local/bin/build", threads: 12,
             megabytes: 74, qos: .default, age: 200, app: 60, script: "build.py"),
        Proc(pid: compiler, parent: 3305, name: "compiler", cpu: 310, path: "/usr/local/bin/compiler",
             threads: 16, megabytes: 1_420, superShare: 0.62, qos: .default, age: 180, app: 60),
        Proc(pid: 3490, parent: 3200, name: "paused-job", cpu: 0, path: "/usr/local/bin/paused-job",
             threads: 1, megabytes: 12, status: .stopped, app: 60),
        Proc(pid: 3502, parent: 3305, name: "leftover", cpu: 0, threads: 0, megabytes: 0, status: .zombie, app: 60),
    ]

    /// Smooth, repeatable movement around an average.
    private static func wave(_ average: Double, _ second: Int, _ phase: Int) -> Double {
        let t = Double(second + phase * 17)
        return max(0, average * (1 + 0.25 * sin(t / 11) + 0.12 * sin(t / 3.7)))
    }

    private static func row(_ p: Proc, second: Int) -> ProcessRow {
        let firstTick = nowMs - UInt64(ticks - 1) * 1000
        let start = firstTick - p.age * 1000
        let seconds = Double(p.age) * 0.2 + Double(second)
        let spiking = p.name == "syncd" && (spikeSecond..<spikeSecond + 5).contains(second)
        let cpu = p.cpu.map { spiking ? 140 : wave($0, second, Int(p.pid)) }
        let average = p.cpu
        let cpuNs = p.cpu.map { UInt64($0 / 100 * seconds * 1e9) }
        let own = p.cpu != nil
        let idle = p.cpu == 0
        return ProcessRow(
            pid: p.pid, ppid: p.parent, name: p.name, uid: own ? 501 : 0, user: p.user,
            startTimeMs: own ? start : nil, path: p.path, appId: p.app, script: p.script, status: own ? p.status : nil,
            threads: own ? p.threads : nil, cpuPct: cpu, cpuAvgPct: average,
            topTierCpuPct: cpu.map { $0 * p.superShare }, cpuTimeNs: cpuNs,
            topTierTimeNs: cpuNs.map { UInt64(Double($0) * p.superShare) }, qos: own ? p.qos : nil,
            footprintBytes: own ? p.megabytes << 20 : nil, neuralBytes: own ? (p.gpu > 10 ? 38 << 20 : 0) : nil,
            // GPU use shows for everyone's processes, network only for your own.
            gpuPct: p.pid == windowServer ? 4.2 : wave(p.gpu, second, Int(p.pid)),
            netInPerS: own ? wave(p.network * 1024, second, 1) : nil, netOutPerS: own ? p.network * 102 : nil,
            diskRead: own ? p.megabytes << 21 : nil, diskWritten: own ? p.megabytes << 19 : nil,
            diskReadPerS: own ? (idle ? 0 : Double(p.megabytes) * 1500) : nil,
            diskWrittenPerS: own ? (idle ? 0 : Double(p.megabytes) * 400) : nil,
            wakeups: own ? UInt64(p.threads) * 5_000 : nil,
            wakeupsPerS: own ? (idle ? 0 : Double(p.threads) * 3) : nil,
            energyNj: cpuNs.map { $0 * 2 }, powerW: cpu.map { $0 * 0.021 },
            nice: p.nice, demoted: own ? p.qos == .background : nil,
            restricted: !own, failed: own ? [] : [FailedField(source: .bsdInfo, errno: 1)]
        )
    }

    /// A short-lived helper: five seconds, every forty.
    private static func linter(second: Int) -> ProcessRow? {
        let run = second / 40
        guard second >= 40, second % 40 < 5 else { return nil }
        return row(Proc(
            pid: 4000 + Int32(run), parent: 3305, name: "linter", cpu: 70,
            path: "/usr/local/bin/linter", threads: 2, megabytes: 34, age: 0, app: 60
        ), second: second)
    }

    // MARK: Snapshots

    /// What the power sensors say.
    enum Power {
        case measured, estimated, stuck, unavailable
    }

    static func snapshot(
        second: Int = ticks - 1, power: Power = .measured, extra: [ProcessRow] = [], without: Set<Int32> = [],
        battery: BatteryInfo? = nil, driveFails: Bool = false
    ) -> Snapshot {
        var rows = procs.map { row($0, second: second) }
        if let helper = linter(second: second) { rows.append(helper) }
        rows = (rows + extra).filter { !without.contains($0.pid) }

        let superLoad = wave(62, second, 1), clusterLoads = [wave(34, second, 2), wave(18, second, 3)]
        let sensors = power != .unavailable
        let cores = (0..<15).map { id -> CoreSample in
            let cluster = id / 5
            let load = min(100, (cluster == 2 ? superLoad : clusterLoads[cluster]) * (0.6 + 0.2 * Double(id % 5)))
            return CoreSample(
                logicalId: UInt32(id), tier: cluster == 2 ? 0 : 1, clusterId: UInt32(cluster),
                userPct: load * 0.8, systemPct: load * 0.2, totalPct: load,
                freqMhz: sensors ? (cluster == 2 ? 4310 : 2890) : nil, activePct: sensors ? load : nil
            )
        }
        func load(_ ids: Range<Int>) -> Double { cores[ids].map(\.totalPct).reduce(0, +) / Double(ids.count) }
        func capacity(_ load: Double, _ mhz: Double, _ top: Double) -> Double? { sensors ? load * mhz / top : nil }
        let (fast, slow) = (load(10..<15), load(0..<10))
        let total = load(0..<15)

        return Snapshot(
            takenAtMs: nowMs - UInt64(ticks - 1 - second) * 1000, intervalMs: 1000,
            chip: topology.chip, topologySource: .deviceTree,
            tiers: [
                TierInfo(index: 0, name: "Super", coreCount: 5, clusterIds: [2], loadPct: fast,
                         freqMhz: sensors ? 4310 : nil, activePct: sensors ? fast : nil, maxFreqMhz: 4608,
                         capacityPct: capacity(fast, 4310, 4608)),
                TierInfo(index: 1, name: "Performance", coreCount: 10, clusterIds: [0, 1], loadPct: slow,
                         freqMhz: sensors ? 2890 : nil, activePct: sensors ? slow : nil, maxFreqMhz: 4380,
                         capacityPct: capacity(slow, 2890, 4380)),
            ],
            clusters: (0..<3).map { c in
                let l = load(c * 5..<c * 5 + 5)
                let (mhz, top) = c == 2 ? (4310.0, 4608.0) : (2890.0, 4380.0)
                return ClusterSample(
                    clusterId: UInt32(c), tier: c == 2 ? 0 : 1, logicalIds: (0..<5).map { UInt32(c * 5 + $0) },
                    loadPct: l, freqMhz: sensors ? UInt32(mhz) : nil, activePct: sensors ? l : nil,
                    capacityPct: capacity(l, mhz, top)
                )
            },
            cores: cores,
            powerStatus: sensors ? .available : .unavailable(reason: "IOReport refused the subscription"),
            powerNote: nil,
            power: sensors ? PowerInfo(
                cpuW: wave(11.4, second, 4), cpuSource: power == .estimated ? .estimated : .measured,
                cpuAgeMs: power == .stuck ? 12_000 : 0, gpuW: wave(1.9, second, 5), aneW: 0, ramW: 0.84,
                chipW: wave(14.6, second, 4), systemW: 21.3
            ) : nil,
            gpu: sensors ? GpuInfo(freqMhz: 712, activePct: wave(23, second, 5)) : nil,
            temps: sensors ? Temps(cpuC: 61, gpuC: 54) : nil,
            fans: sensors ? [FanInfo(name: "Fan 1", rpm: 1204, maxRpm: 4900)] : [],
            memory: sensors ? MemoryInfo(
                ramTotal: 48 << 30, ramUsed: 31 << 30, swapTotal: 4 << 30, swapUsed: 1 << 30,
                pressurePct: UInt8(wave(38, second, 6))
            ) : nil,
            network: NetworkInfo(
                inPerS: wave(380 * 1024, second, 1), outPerS: wave(46 * 1024, second, 7),
                vpnInPerS: 12 * 1024, vpnOutPerS: 3 * 1024
            ),
            disk: DiskInfo(readPerS: wave(4.1 * 1_048_576, second, 8), writtenPerS: wave(1.3 * 1_048_576, second, 9), drives: [
                DriveInfo(name: "Made-up SSD", internal: true, health: DriveHealth(
                    warning: driveFails, tempC: 44, usedPct: driveFails ? 101 : 2, sparePct: driveFails ? 3 : 100,
                    writtenBytes: 18_200_000_000_000, mediaErrors: driveFails ? 17 : 0
                )),
            ]),
            battery: battery, processGpu: UsageReading(status: .available, intervalMs: 1000),
            processNetwork: UsageReading(status: .available, intervalMs: 1000),
            apps: apps, processes: rows, cpuUserPct: total * 0.8, cpuSystemPct: total * 0.2, cpuTotalPct: total,
            processCount: UInt32(rows.count), threadCount: 214,
            restrictedCount: UInt32(rows.count(where: \.restricted)),
            loadAvg: LoadAverage(one: 4.21, five: 3.87, fifteen: 3.02),
            bootTimeMs: nowMs - 266_400_000
        )
    }

    static let battery = BatteryInfo(
        chargePct: 64, state: .discharging, pluggedIn: false, powerW: -8.4, minutesLeft: 161, cycles: 212,
        tempC: 31, maxCapacityPct: 91
    )
    static let weakCharger = BatteryInfo(
        chargePct: 9, state: .discharging, pluggedIn: true, powerW: -5, minutesLeft: nil, cycles: 940,
        tempC: 36, maxCapacityPct: 78
    )

    /// Five minutes of ticks through the real model. In the last one a
    /// process has just started and another has just exited.
    @MainActor static func model(
        inspecting pid: Int32? = nil, pinned: Set<String> = ["Orbit Helper (Renderer)"],
        layout: ProcessLayout = .tree, power: Power = .measured, exits: Set<Int32> = [], closed: Set<Int32> = []
    ) -> MetronModel {
        let model = MetronModel(thermal: .nominal)
        model.highlightChanges = true
        model.shadesCells = true
        model.alertRules = []
        model.query = ProcessQuery(scope: .all, layout: layout, filter: "", sort: .cpuAvg, ascending: false, pinned: pinned)
        model.apply(topology: topology)
        model.collapsed = closed

        let old = Proc(pid: 3400, parent: 3305, name: "packager", cpu: 88, path: "/usr/local/bin/packager",
                       threads: 6, megabytes: 210, age: 60, app: 60)
        var new = row(Proc(pid: 3611, parent: 3305, name: "linker", cpu: 96, path: "/usr/local/bin/linker",
                           threads: 4, megabytes: 540, superShare: 0.95, app: 60), second: ticks - 1)
        new.startTimeMs = nowMs - 400
        new.cpuTimeNs = 380_000_000
        new.topTierTimeNs = 361_000_000
        // macOS has no split for a process it hides, nor for one that exited.
        let readable = procs.contains { $0.pid == pid && $0.cpu != nil }
        // One more than fits the graph: the grid is put in order every other
        // tick, and the last one must be such a tick.
        for second in -1..<ticks {
            let last = second == ticks - 1
            // Selected before the last tick, which then brings its QoS split.
            if second == ticks - 2 { model.selectedPid = pid }
            let tick = SamplerActor.Tick(
                snapshot: snapshot(
                    second: second, power: power, extra: [last ? new : row(old, second: second)], without: last ? exits : []
                ),
                events: second == spikeSecond ? [spike] : [], insights: last ? insights : nil,
                duration: .milliseconds(40), recording: nil,
                qosTimes: readable && !(last && !exits.isEmpty) ? qosTimes : []
            )
            model.apply(tick, inspecting: model.selectedPid, thermal: .nominal)
        }
        return model
    }

    /// Rust finds the events and adds up the totals (`metron-model`), which
    /// made-up snapshots never reach, so both are written out here.
    private static let spike = MetronEvent(
        time: ago(Double(ticks - 1 - spikeSecond)), kind: .spike, pid: 940, name: "syncd",
        detail: "140% CPU, 60 s average 1.2%"
    )

    static let insights: Insights = {
        func row(
            _ name: String, _ cpuSeconds: Double, _ peak: Double, starts: UInt32 = 0, exits: UInt32 = 0,
            spike: MetronEvent? = nil
        ) -> InsightRow {
            InsightRow(
                name: name, cpuSeconds: cpuSeconds, peakCpuPct: peak, peakTimeMs: peak > 0 ? nowMs : nil,
                spikes: spike == nil ? 0 : 1, lastSpikeMs: spike?.timeMs, starts: starts, exits: exits
            )
        }
        return Insights(sinceMs: nowMs - UInt64(ticks - 1) * 1000, rows: [
            row("Orbit", 41.715, 18), row("Orbit Helper (GPU)", 27.085, 12.2),
            row("Orbit Helper (Renderer)", 137.675, 62.4), row("Quill", 17.955, 7.8),
            row("build", 9.075, 3.9), row("compiler", 924.075, 404.6), row("leftover", 0, 0),
            row("linker", 1.005, 100.1, starts: 1), row("linter", 23.595, 91, starts: 7, exits: 7),
            row("packager", 264.295, 120, exits: 1), row("paused-job", 0, 0), row("shell", 0, 0),
            row("syncd", 10.585, 140, spike: spike),
        ])
    }()

    static let qosTimes = [
        QosTime(qos: .userInteractive, cpuNs: 0),
        QosTime(qos: .userInitiated, cpuNs: 412_000_000_000),
        QosTime(qos: .default, cpuNs: 96_500_000_000),
        QosTime(qos: .utility, cpuNs: 38_200_000_000),
        QosTime(qos: .background, cpuNs: 1_900_000_000),
    ]

    // MARK: Events, recordings, alerts

    private static func ago(_ seconds: Double) -> Date { now.addingTimeInterval(-seconds) }

    /// One of every kind, oldest first.
    static let events: EventLog = {
        var log = EventLog()
        log.append([
            MetronEvent(time: ago(272), kind: .frontmost, pid: 3010, name: "Quill", detail: "is frontmost"),
            MetronEvent(time: ago(240), kind: .recording, name: "Recording started", detail: "metron-2026-01-15.csv"),
            MetronEvent(time: ago(214), kind: .started, pid: 3311, name: "compiler", detail: "alex · parent build"),
            MetronEvent(time: ago(188), kind: .spike, pid: 3311, name: "compiler", detail: "CPU 310% (60 s average 12%)"),
            MetronEvent(time: ago(160), kind: .recording, name: "Recording saved", detail: "80 rows · CPU average 34%"),
            MetronEvent(time: ago(96), kind: .alert, pid: 3311, name: "comp*", detail: "310% for 10 s"),
            MetronEvent(time: ago(71), kind: .thermal, name: "Thermal state Fair", detail: "was Nominal"),
            MetronEvent(time: ago(12), kind: .exited, pid: 3400, name: "packager", detail: "ran 5 m 58 s · CPU time 5:15.00"),
        ])
        return log
    }()

    static let recordingSpans = [RecordingSpan(start: ago(240), end: ago(160))]

    static let recording = RecordingStatus(
        systemPath: "/tmp/metron.csv", procsPath: "/tmp/metron-procs.csv", startedAtMs: nowMs - 83_000,
        active: true, rows: 83, procRows: 1_240, seconds: 83, cpuAvgPct: 34, cpuPeakPct: 71,
        chipAvgW: 14, chipPeakW: 22, energyJ: 1_160, cpuTempMaxC: 66, error: nil
    )

    static let alertRules = [
        AlertRule(nameMatch: "comp*", thresholdPct: 300, holdSeconds: 10),
        AlertRule(nameMatch: "Orbit Helper*", thresholdPct: 150, holdSeconds: 60),
        AlertRule(enabled: false, nameMatch: "syncd", thresholdPct: 50, holdSeconds: 120),
    ]
}
