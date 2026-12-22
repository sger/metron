import Foundation
import Testing
@testable import MetronKit

/// Writes what this code makes of invented processes to a file, and
/// `crates/metron-view/tests/parity.rs` must get the same from the Rust code
/// that will replace it. Run it with `METRON_RECORD_PARITY=1` to write the
/// file after a change here.
///
/// Dates are left out: they depend on the region and the version of macOS.
@Suite struct ParityTests {
    private static let file = URL(filePath: #filePath)
        .deletingLastPathComponent().appending(path: "../../../../crates/metron-view/tests/fixtures/swift.json")
        .standardizedFileURL

    @Test func theRustCodeIsComparedWithThis() throws {
        let text = Parity().json
        if ProcessInfo.processInfo.environment["METRON_RECORD_PARITY"] == "1" {
            try Data(text.utf8).write(to: Self.file)
        }
        let recorded = try String(decoding: Data(contentsOf: Self.file), as: UTF8.self)
        // Not `text == recorded` in the macro: a failure would print both.
        let isSame = text == recorded
        #expect(isSame, "MetronKit changed. Record it again, and change crates/metron-view too.")
    }
}

/// Invented processes and everything MetronKit says about them.
///
/// Figures that get added up are multiples of 1/16, so that their sums don't
/// depend on the order.
private struct Parity {
    private var random = Random()
    private var rows: [ProcessRow] = []
    private var exited: [ProcessRow] = []
    private var machine: Snapshot

    private static let apps: [AppInfo] = (1...24).map { n in
        AppInfo(id: UInt64(n) * 7, name: names[Int(n) % names.count], path: n % 6 == 0 ? nil : "/Applications/App \(n).app")
    }

    private static let names = [
        "Orbit", "orbit", "Orbit Helper", "node9", "node10", "Node 2", "node09x", "cargo", "rustc", "Rustc-2", "_agent",
        "[kernel]", "Übersicht", "über", "éclair", "zebra", "日本語", "com.example.sync", "com.example.Sync.10",
        "com.example.sync.9", "v1.10", "v1.9", "~tmp", "a b", "a.b", "7zip", "77", "x12345678901234567890123",
        "x12345678901234567890124", "Orbit Helper (Renderer)",
    ]

    init() {
        machine = Self.machine
        for i in 0..<300 { rows.append(process(pid: i < 2 ? Int32(i) : Int32(i * 3 + 1), index: i)) }
        for i in 0..<12 {
            // The first one's pid is running again.
            exited.append(process(pid: i == 0 ? rows[50].pid : Int32(5000 + i), index: 300 + i))
        }
        machine.apps = Self.apps
        machine.processes = rows
        machine.processCount = UInt32(rows.count)
        machine.restrictedCount = UInt32(rows.count { $0.restricted })
    }

    private mutating func process(pid: Int32, index: Int) -> ProcessRow {
        let isRestricted = index < 2 || random.below(6) == 0
        let isIdle = random.below(3) == 0
        /// Up to `most`, in sixteenths; sometimes missing, often nothing.
        func figure(_ random: inout Random, _ most: Int, missing: Int = 9) -> Double? {
            if isRestricted || random.below(missing) == 0 { return nil }
            return isIdle ? Double(random.below(3)) / 16 : Double(random.below(most * 16)) / 16
        }
        func count(_ random: inout Random, _ bits: Int, missing: Int = 9) -> UInt64? {
            if isRestricted || random.below(missing) == 0 { return nil }
            return random.next() >> UInt64(64 - random.below(bits + 1))
        }
        let app: UInt64? = switch random.below(10) {
        case 0...5: UInt64(1 + random.below(24)) * 7
        case 6: 999 // not in the list of apps
        default: nil
        }
        var row = ProcessRow(
            pid: pid, ppid: pid, name: Self.names[random.below(Self.names.count)], uid: UInt32(random.below(600)),
            user: ["dev", "Alex", "root", "_www", nil][random.below(5)], startTimeMs: isRestricted ? nil : random.next() >> 24,
            path: nil, appId: app, script: random.below(12) == 0 ? ["train.py", "Build.SH"][random.below(2)] : nil,
            status: [.running, .running, .sleeping, .idle, .stopped, .zombie, nil][random.below(7)],
            threads: isRestricted ? nil : UInt32(random.below(90)), cpuPct: figure(&random, 420), cpuAvgPct: figure(&random, 200),
            topTierCpuPct: figure(&random, 90), cpuTimeNs: count(&random, 55), topTierTimeNs: count(&random, 50),
            qos: [nil, .userInteractive, .userInitiated, .default, .utility, .background, .maintenance, .unspecified][random.below(8)],
            footprintBytes: count(&random, 36), neuralBytes: count(&random, 30), gpuPct: figure(&random, 100, missing: 2),
            netInPerS: figure(&random, 4_000_000, missing: 2), netOutPerS: figure(&random, 90_000, missing: 2),
            diskRead: count(&random, 40), diskWritten: count(&random, 40), diskReadPerS: figure(&random, 90_000_000),
            diskWrittenPerS: figure(&random, 2_000_000), wakeups: count(&random, 30), wakeupsPerS: figure(&random, 900),
            energyNj: count(&random, 45), powerW: figure(&random, 4), nice: [nil, 0, 0, 5, -10][random.below(5)],
            demoted: [nil, false, false, true][random.below(4)], restricted: isRestricted, failed: []
        )
        switch random.below(8) {
        case 0: row.ppid = nil
        case 1: row.ppid = 9999 // gone
        case 2, 3, 4: row.ppid = 1
        default: row.ppid = rows.isEmpty ? pid : rows[random.below(rows.count)].pid
        }
        // Everything of the bundle stands still in some apps.
        if let app, random.below(4) > 0 {
            row.path = "/Applications/App \(app / 7).app/Contents/MacOS/\(row.name)"
            if app % 5 == 0 { row.status = .stopped }
        } else if random.below(3) > 0 {
            row.path = "/usr/local/bin/\(row.name)"
        }
        if isRestricted {
            row.failed = [FailedField(source: .bsdInfo, errno: 1), FailedField(source: .rusage, errno: 3)]
        }
        return row
    }

    // MARK: What is written

    /// One line per entry, so a change is easy to find.
    var json: String {
        let sections: [(String, [JSON])] = [
            ("rows", rows.map(JSON.init(record:))),
            ("exited", exited.map(JSON.init(record:))),
            ("machine", [JSON(record: without(processes: machine))]),
            ("lists", lists), ("later", later), ("cells", cells), ("columns", columns), ("presets", presets),
            ("totals", totals), ("tiles", tiles), ("busiest", busiest), ("sources", sources), ("formats", formats),
        ]
        return "{\n" + sections.map { name, entries in
            "\"\(name)\": [\n" + entries.map(\.text).joined(separator: ",\n") + "\n]"
        }.joined(separator: ",\n") + "\n}\n"
    }

    private func without(processes s: Snapshot) -> Snapshot {
        var s = s
        s.processes = []
        return s
    }

    private func arranged(_ query: ProcessQuery, collapsed: Set<Int32> = []) -> ProcessArrangement {
        arrange(rows, exited: exited, apps: Self.apps, query: query, collapsed: collapsed)
    }

    /// The first ten rows of the tree that have others below them.
    private var closed: Set<Int32> {
        Set(arranged(ProcessQuery()).shape.children.keys.sorted().dropFirst(2).prefix(10))
    }

    private var lists: [JSON] {
        var queries: [ProcessQuery] = []
        for column in ProcessColumn.allCases {
            for ascending in [false, true] {
                queries.append(ProcessQuery(layout: .flat, sort: column, ascending: ascending))
            }
        }
        for layout in ProcessLayout.allCases {
            for scope in ProcessScope.allCases {
                for column in [ProcessColumn.cpu, .name, .footprint] {
                    queries.append(ProcessQuery(scope: scope, layout: layout, sort: column, ascending: column == .name))
                }
                queries.append(ProcessQuery(scope: scope, layout: layout, pinned: ["Orbit", "cargo", "nobody"]))
            }
            queries += Self.filters.map { ProcessQuery(layout: layout, filter: $0) }
        }
        queries.append(ProcessQuery(scope: .active, layout: .tree, filter: "orbit", pinned: ["rustc"]))
        return queries.map { list($0) } + [
            list(ProcessQuery(), collapsed: closed), list(ProcessQuery(scope: .active), collapsed: closed),
            list(ProcessQuery(sort: .footprint, pinned: ["Orbit"]), collapsed: closed),
            list(ProcessQuery(scope: .active, sort: .threads), collapsed: [1]),
        ]
    }

    private static let filters = [
        "orbit", "ORBIT helper", "\"orbit helper\"", "!orbit", "app:node", "name:sync !app:orbit", "user:alex", "path:/usr/local",
        "path:contents !user:dev", "ÜBER", "é", "日本", "77", "1", "cpu:>50", "cpu:>=12.5%", "cpu:<1", "!cpu:>0", "cpu:=0",
        "gpu:>10", "mem:>1g", "mem:<1,5gb", "mem:200", "mem:>100k", "disk:>5m", "net:>100k", "net:<=1m orbit", "cpu:",
        "cpu:> orbit", "mem:>1q", "std::sync", "app:", "train", "“a b”", "nothing at all",
    ]

    private func list(_ query: ProcessQuery, collapsed: Set<Int32> = []) -> JSON {
        let a = arranged(query, collapsed: collapsed)
        return [
            "scope": .text(query.scope.rawValue), "layout": .text(query.layout.rawValue), "filter": .text(query.filter),
            "sort": .text(query.sort.rawValue), "ascending": .bool(query.ascending),
            "pinned": .list(query.pinned.sorted().map(JSON.text)), "collapsed": .pids(collapsed),
            "needs": .list([.bool(ProcessFilter(query.filter).needsGpu), .bool(ProcessFilter(query.filter).needsNetwork)]),
            "forest": .text(forest(a)), "context": .pids(a.context), "exited": .pids(a.exited), "found": .int(a.matchedCount),
            "matched": .optional(a.matched.map { totals($0) }),
            "whole": .pids(Set(a.groups.keys.filter { a.groups[$0]!.isWhole })),
            // Searching changes nothing about them.
            "titles": a.isFiltered ? .null : .list(titles(a)),
        ]
    }

    /// `1(4 7(10)) 13`.
    private func forest(_ a: ProcessArrangement) -> String {
        func row(_ pid: Int32) -> String {
            let children = a.children(of: pid)
            return children.isEmpty ? "\(pid)" : "\(pid)(\(children.map(row).joined(separator: " ")))"
        }
        return a.roots.map(row).joined(separator: " ")
    }

    /// Of the rows that stand for several processes.
    private func titles(_ a: ProcessArrangement) -> [JSON] {
        (a.groups.keys.sorted() + a.totals.keys.sorted()).filter { $0 < 0 || a.totals[$0] != nil }.map { pid in
            let (title, row) = (a.title(of: pid), a.shown(pid)!)
            return .list([
                .int(Int(pid)), .text(title.name), .optional(title.badge.map(JSON.text)), .optional(title.detail.map(JSON.text)),
                .bool(title.isPaused), .text(title.spoken), .optional(a.totalsNote(for: pid).map(JSON.text)),
                .bool(row.restricted), .int(a.processes(in: pid).count),
                .text(ProcessColumn.allCases.map { ProcessFormat.text($0, row) }.joined(separator: "|")),
                .list(a.historyNames(pid).map(JSON.text)),
            ])
        }
    }

    /// The next tick: some processes are gone, and CPU % is another figure.
    private var later: [JSON] {
        let next = rows.filter { $0.pid % 7 != 3 }.map { row in
            var row = row
            row.cpuPct = row.threads.map(Double.init)
            return row
        }
        return ProcessLayout.allCases.map { layout in
            let query = ProcessQuery(layout: layout)
            let old = arranged(query)
            let new = arrange(next, apps: Self.apps, query: query)
            let (kept, held) = (new.keepingOrder(of: old), new.holdingOrder(of: old))
            return [
                "layout": .text(layout.rawValue), "kept": .text(forest(kept)), "exited": .pids(kept.exited),
                "held": .text(forest(held)),
            ]
        }
    }

    private var cells: [JSON] {
        (rows + exited).map { row in
            .list([
                .text(ProcessColumn.allCases.map { ProcessFormat.text($0, row) }.joined(separator: "|")),
                .text(ProcessColumn.allCases.map { String(Shade.of($0, row)) }.joined()),
                .list(ProcessColumn.allCases.compactMap { ProcessFormat.tooltip($0, row) }.map(JSON.text)),
                .text(ProcessFormat.status(row.status)), .bool(isActive(row)),
                .optional(ProcessFormat.topTierShare(row).map { .text(ProcessFormat.percent($0 * 100)) }),
            ])
        }
    }

    private var columns: [JSON] {
        ProcessColumn.allCases.map { column in
            .list([
                .text(column.rawValue), .text(column.title), .text(column.title(topTier: "Super")),
                .optional(column.help(topTier: nil).map(JSON.text)), .optional(column.help(topTier: "Super").map(JSON.text)),
                .bool(column.isSortable), .bool(column.defaultAscending), .bool(column.isNumeric),
            ])
        }
    }

    private var presets: [JSON] {
        ColumnPreset.allCases.map { preset in
            .list([.text(preset.title)]
                + ProcessColumn.allCases.filter(preset.columns.contains).map { .text($0.rawValue) })
        }
    }

    private var totals: [JSON] {
        let filters = ["orbit", "cpu:>50", "nothing at all"]
        return [columnTotals(machine, listed: rows.count, matched: nil), columnTotals(machine, listed: 7, matched: nil)]
            .map(totals)
            + filters.map { filter in
                let a = arranged(ProcessQuery(filter: filter))
                return totals(columnTotals(machine, listed: a.matchedCount, matched: a.matched))
            }
    }

    private func totals(_ totals: [ProcessColumn: ColumnTotal]) -> JSON {
        .list(ProcessColumn.allCases.compactMap { column in
            totals[column].map { .list([.text(column.rawValue), .text($0.text), .text($0.note)]) }
        })
    }

    private func totals(_ m: ProcessTotals) -> JSON {
        .list([
            .int(m.count), .optional(m.cpuPct.map(JSON.number)), .optional(m.footprintBytes.map { .int(Int($0)) }),
            .optional(m.gpuPct.map(JSON.number)), .optional(m.powerW.map(JSON.number)),
        ])
    }

    private static let tiles: [Tile] = [.cluster(0), .cluster(1), .cluster(2), .gpu, .memory, .network, .disk, .battery, .power]

    private var tiles: [JSON] {
        Self.tiles.map { tile in
            .list(topProcesses(rows, limit: 12) { tile.share(of: $0, in: machine) }
                .map { .text("\($0.row.pid) \(tile.text($0.value))") })
        }
    }

    private var busiest: [JSON] {
        [
            .list(busiestNames(rows, limit: 12).map { .text("\($0.name)|\($0.count)|\($0.pid)|\($0.load)") }),
            .list(busiestApps(machine, limit: 12).map {
                .text("\($0.name)|\($0.path ?? "")|\($0.count)|\($0.pid)|\($0.rowId)|\(ProcessFormat.percent($0.cpuPct))")
            }),
        ]
    }

    private var sources: [JSON] {
        var refused = machine
        refused.powerStatus = .unavailable(reason: "IOReport said no")
        refused.processGpu = UsageReading(status: .unavailable(reason: "no such service"), intervalMs: nil)
        (refused.disk, refused.network, refused.processNetwork) = (nil, nil, nil)
        var off = machine
        off.powerStatus = .notRead
        var partly = machine
        partly.power?.cpuW = nil
        partly.temps?.gpuC = nil
        partly.memory?.pressurePct = nil
        partly.fans = []
        (partly.battery, partly.tiers) = (nil, [partly.tiers[0]])
        return [machine, refused, off, partly].map { s in
            .text(SourceReport(s, topology: Self.topology).text(version: "1.2", model: "Mac1,1", macOS: "27.0", chip: "Chip"))
        }
    }

    // MARK: Formats

    private var formats: [JSON] {
        func probe(_ name: String, _ values: [Double], _ text: (Double) -> String) -> JSON {
            ["name": .text(name), "in": .list(values.map(JSON.number)), "out": .list(values.map { .text(text($0)) })]
        }
        let small = [0, 0.04, 0.05, 0.25, 0.35, 0.45, 0.5, 0.75, 0.96, 0.999, 0.9996, 1, 1.005, 1.5, 2.5, 3.5, 9.94, 9.95, 9.96, 9.99, 10.5]
        let large = [11.5, 99.94, 99.95, 100, 149.5, 250.5, 999.4, 999.5, 1023, 1023.5, 1024, 1535.9, 123_456.75, 1_022_976, 1_023_488,
                     1_048_576, 5_452_595.2, 1e8, 1_073_741_824, 5e9, 3.3e12, 9e15]
        let all = small + large
        let counts = (0...62).map { Double(UInt64(1) << UInt64($0 % 53)) + Double($0 % 3) }
        return [
            probe("percent", all, ProcessFormat.percent), probe("power", all, ProcessFormat.power),
            probe("bytes_per_s", all, ProcessFormat.bytesPerSecond), probe("rate", all, ProcessFormat.rate),
            probe("bytes", counts) { ProcessFormat.bytes(UInt64($0)) },
            probe("cpu_time", counts) { ProcessFormat.cpuTime(UInt64($0)) },
            probe("uptime", counts) { ProcessFormat.uptime(ms: UInt64($0)) },
            probe("duration", counts) { duration($0 / 1000) },
            probe("load", all) { BusyName(name: "", count: 1, cpuPct: $0, pid: 1).load },
            probe("cpu_figure", all, Figure.cpu.text), probe("network_figure", all, Figure.network.text),
            probe("cpu_top", all) { "\(Figure.cpu.top(peak: $0))" }, probe("network_top", all) { "\(Figure.network.top(peak: $0))" },
            probe("load_average", all) { ProcessFormat.loadAverage(LoadAverage(one: $0, five: 0.005, fifteen: 0.015)) },
            probe("cpu_watts", all) {
                ProcessFormat.cpuWatts(PowerInfo(
                    cpuW: $0, cpuSource: .estimated, cpuAgeMs: 0, gpuW: 0, aneW: 0, ramW: 0, chipW: 0, systemW: nil
                ))
            },
            probe("drive", all) {
                DriveInfo(name: "", internal: true, health: DriveHealth(
                    warning: false, tempC: nil, usedPct: 1, sparePct: 100, writtenBytes: UInt64($0 * 1000), mediaErrors: 0
                )).summary
            },
            probe("battery", all) {
                BatteryInfo(chargePct: 5, state: .discharging, pluggedIn: true, powerW: -$0, minutesLeft: nil,
                            cycles: nil, tempC: nil, maxCapacityPct: nil).summary
            },
        ]
    }

    // MARK: The Mac

    private static let topology = Topology(
        chip: "Test", tiers: [
            Tier(index: 0, name: "Super", coreCount: 5, l2CacheBytes: 0, clusterType: nil, clusterIds: [2]),
            Tier(index: 1, name: "Performance", coreCount: 10, l2CacheBytes: 0, clusterType: nil, clusterIds: [0, 1]),
        ], cpus: [], source: .assumed, note: nil
    )

    private static let machine = Snapshot(
        takenAtMs: 1_768_471_200_000, intervalMs: 1000, chip: "Test", topologySource: .deviceTree,
        tiers: topology.tiers.map {
            TierInfo(
                index: $0.index, name: $0.name, coreCount: $0.coreCount, clusterIds: $0.clusterIds, loadPct: 37.5,
                freqMhz: 2700, activePct: 40, maxFreqMhz: 4608, capacityPct: 20
            )
        },
        clusters: [(0, 1), (1, 1), (2, 0)].map { id, tier in
            ClusterSample(clusterId: id, tier: tier, logicalIds: [], loadPct: 12.5, freqMhz: nil, activePct: nil, capacityPct: nil)
        },
        cores: [], powerStatus: .available, powerNote: nil,
        power: PowerInfo(cpuW: 6.5, cpuSource: .measured, cpuAgeMs: 0, gpuW: 0.5, aneW: 0, ramW: 0.75, chipW: 8.25, systemW: 21),
        gpu: GpuInfo(freqMhz: 900, activePct: 12.5), temps: Temps(cpuC: 61.5, gpuC: 55), fans: [
            FanInfo(name: "Fan 1", rpm: 1200, maxRpm: 4900), FanInfo(name: "Fan 2", rpm: 0, maxRpm: nil),
        ],
        memory: MemoryInfo(ramTotal: 48 << 30, ramUsed: 21_260_088_115, swapTotal: 0, swapUsed: 0, pressurePct: 40),
        network: NetworkInfo(inPerS: 1_500_000, outPerS: 2048, vpnInPerS: 0, vpnOutPerS: 0),
        disk: DiskInfo(readPerS: 5_000_000, writtenPerS: 0.25, drives: [
            DriveInfo(name: "Inside", internal: true, health: DriveHealth(
                warning: false, tempC: 41, usedPct: 1, sparePct: 100, writtenBytes: 18_240_000_000_000, mediaErrors: 0
            )),
            DriveInfo(name: "Outside", internal: false, health: nil),
        ]),
        battery: BatteryInfo(
            chargePct: 80, state: .charging, pluggedIn: true, powerW: nil, minutesLeft: 35, cycles: 12, tempC: 30, maxCapacityPct: nil
        ),
        processGpu: UsageReading(status: .available, intervalMs: 1000), processNetwork: UsageReading(status: .notRead, intervalMs: nil),
        processes: [], cpuUserPct: 30, cpuSystemPct: 7.5, cpuTotalPct: 37.5, processCount: 0, threadCount: 0,
        restrictedCount: 0, loadAvg: nil, bootTimeMs: nil
    )
}

/// The same numbers on every run (SplitMix64).
private struct Random {
    private var state: UInt64 = 42

    mutating func next() -> UInt64 {
        state &+= 0x9E37_79B9_7F4A_7C15
        var z = state
        z = (z ^ (z >> 30)) &* 0xBF58_476D_1CE4_E5B9
        z = (z ^ (z >> 27)) &* 0x94D0_49BB_1331_11EB
        return z ^ (z >> 31)
    }

    mutating func below(_ limit: Int) -> Int { Int(next() % UInt64(limit)) }
}

/// Just enough JSON to write numbers exactly and keys in a fixed order.
private enum JSON: ExpressibleByDictionaryLiteral {
    case null, bool(Bool), int(Int), number(Double), text(String), list([JSON]), object([(String, JSON)])

    init(dictionaryLiteral elements: (String, JSON)...) { self = .object(elements) }

    static func optional(_ value: JSON?) -> JSON { value ?? .null }
    static func pids(_ pids: Set<Int32>) -> JSON { .list(pids.sorted().map { .int(Int($0)) }) }

    /// A record from Rust, with the names and values Rust's own JSON has.
    /// What is nil is left out.
    init(record: Any) {
        switch record {
        case let v as Bool: self = .bool(v)
        case let v as Double: self = .number(v)
        case let v as String: self = .text(v)
        case let v as any BinaryInteger: self = .int(Int(v))
        case let v as [Any]: self = .list(v.map(JSON.init(record:)))
        case let v as SourceStatus: self = .object(Self.status(v))
        case let v as UsageReading:
            self = .object(Self.status(v.status) + (v.intervalMs.map { [("interval_ms", .number($0))] } ?? []))
        default:
            let mirror = Mirror(reflecting: record)
            guard mirror.displayStyle == .struct else {
                self = .text(Self.snake(String(describing: record)))
                return
            }
            self = .object(mirror.children.compactMap { child in
                let value = Mirror(reflecting: child.value)
                if value.displayStyle != .optional { return (Self.snake(child.label!), JSON(record: child.value)) }
                return value.children.first.map { (Self.snake(child.label!), JSON(record: $0.value)) }
            })
        }
    }

    private static func status(_ status: SourceStatus) -> [(String, JSON)] {
        switch status {
        case .available: [("state", .text("available"))]
        case .notRead: [("state", .text("not_read"))]
        case .unavailable(let reason): [("state", .text("unavailable")), ("reason", .text(reason))]
        }
    }

    /// `netInPerS` is `net_in_per_s`.
    private static func snake(_ name: String) -> String {
        name.reduce(into: "") { $0 += $1.isUppercase ? "_" + $1.lowercased() : String($1) }
    }

    var text: String {
        switch self {
        case .null: "null"
        case .bool(let v): "\(v)"
        case .int(let v): "\(v)"
        case .number(let v): "\(v)"
        case .list(let v): "[" + v.map(\.text).joined(separator: ",") + "]"
        case .object(let v): "{" + v.map { "\(Self.quoted($0)):\($1.text)" }.joined(separator: ",") + "}"
        case .text(let v): Self.quoted(v)
        }
    }

    private static func quoted(_ s: String) -> String {
        "\"" + s.replacing("\\", with: "\\\\").replacing("\"", with: "\\\"").replacing("\n", with: "\\n") + "\""
    }
}
