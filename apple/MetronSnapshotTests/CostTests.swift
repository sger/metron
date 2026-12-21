import AppKit
import Darwin
import MetronKit
import SwiftUI
import Testing

/// What one tick costs the main window, in instructions: unlike CPU time,
/// that hardly depends on which core macOS picks or on what else runs. The
/// ticks are made up but modelled on a busy developer Mac, and are the same
/// every time, so versions can be compared. Run by `scripts/ui-cost.sh`.
@Suite(.serialized, .enabled(if: ProcessInfo.processInfo.environment["UI_COST"] != nil))
@MainActor struct CostTests {
    /// In millions of instructions; at one tick a second, 100 is about 1 %
    /// of a core.
    @Test(arguments: [ProcessScope.active, .all]) func window(_ scope: ProcessScope) {
        forgetSavedState()
        let model = MetronModel(thermal: .nominal)
        model.alertRules = []
        model.query = ProcessQuery(scope: scope, layout: .tree, filter: "", sort: .cpu, ascending: false, pinned: [])
        model.apply(topology: Fixture.topology)
        var load = BusyMac()
        func tick() {
            model.apply(load.next(), inspecting: nil, thermal: .nominal)
            RunLoop.main.run(until: Date(timeIntervalSinceNow: 0.03))
        }

        // On screen, because macOS doesn't draw windows nobody can see. It
        // never takes the focus.
        let host = NSHostingView(rootView: ContentView(model: model))
        let window = NSWindow(
            contentRect: NSRect(x: 40, y: 40, width: 1600, height: 1000),
            styleMask: .borderless, backing: .buffered, defer: false
        )
        window.isReleasedWhenClosed = false
        window.contentView = host
        window.level = .floating
        window.orderFrontRegardless()
        defer { window.contentView = nil; window.close() }

        for _ in 0..<70 { tick() } // the 60 s averages settle
        // The rows are put in order every other tick.
        var ordered = 0.0, kept = 0.0
        let pairs = 20
        for _ in 0..<pairs {
            for _ in 0..<2 {
                let shape = model.arrangement.shape
                let before = instructions()
                tick()
                let used = Double(instructions() - before) / 1e6
                if model.arrangement.shape == shape { kept += used } else { ordered += used }
            }
        }
        let n = Double(pairs)
        print(String(
            format: "UI-COST %@: %.0f M instructions per tick (%.0f when rows are put in order, %.0f otherwise), %d rows",
            scope.rawValue, (ordered + kept) / n / 2, ordered / n, kept / n, model.arrangement.matchedCount
        ))
    }

    /// The Timeline on the last hour reads and draws it again every five
    /// seconds; zooming does so as fast as it can.
    @Test(arguments: [0, 5]) func timeline(lines: Int) async {
        let model = TimelineModel(folder: HistoryFixture.folder, clock: { Fixture.now })
        await model.goToNow()
        for name in ["compiler", "Quill Helper (Renderer)", "Quill", "Tuner", "syncd"].prefix(lines) {
            await model.toggle(name)
        }
        let window = NSWindow(
            contentRect: NSRect(x: 40, y: 40, width: 1040, height: 680), styleMask: .borderless, backing: .buffered,
            defer: false
        )
        window.isReleasedWhenClosed = false
        window.contentView = NSHostingView(rootView: TimelineScreen(model: model))
        window.level = .floating
        window.orderFrontRegardless()
        defer { window.contentView = nil; window.close() }
        try? await Task.sleep(for: .seconds(1))

        let (start, clock, steps) = (instructions(), ContinuousClock.now, 20)
        for step in 0..<steps {
            await model.zoom(by: step % 2 == 0 ? 0.9 : 1 / 0.9, at: 0.5)
            window.contentView?.layoutSubtreeIfNeeded()
            try? await Task.sleep(for: .milliseconds(20))
        }
        let time = (ContinuousClock.now - clock) / steps
        print("UI-COST timeline with \(lines) lines: \((instructions() - start) / 1_000_000 / UInt64(steps)) M instructions and \(time) per redraw")
    }

    /// The strip on its own: reading and drawing a week, which happens every
    /// five minutes, and moving its window. That reads the graphs' data too,
    /// but doesn't draw them.
    @Test func strip() async {
        let model = TimelineModel(folder: HistoryFixture.folder, clock: { Fixture.now })
        await model.goToNow()
        await model.loadOverview()
        let window = NSWindow(
            contentRect: NSRect(x: 40, y: 40, width: 1016, height: 30), styleMask: .borderless, backing: .buffered,
            defer: false
        )
        window.isReleasedWhenClosed = false
        window.contentView = NSHostingView(rootView: TimelineStrip(model: model))
        window.level = .floating
        window.orderFrontRegardless()
        defer { window.contentView = nil; window.close() }
        try? await Task.sleep(for: .seconds(1))

        func cost(_ change: () async -> Void) async -> UInt64 {
            let start = instructions()
            for _ in 0..<20 {
                await change()
                window.contentView?.layoutSubtreeIfNeeded()
                try? await Task.sleep(for: .milliseconds(20))
            }
            return (instructions() - start) / 20_000_000
        }
        let range = model.range
        let read = await cost { await model.loadOverview() }
        var step = 0.0
        let move = await cost {
            step += 1
            await model.drag(.window, by: -3600 * step, since: range)
        }
        print("UI-COST strip: \(read) M instructions to read a week again, \(move) M per move with the graph's data")
    }

    private func instructions() -> UInt64 {
        var usage = rusage_info_v6()
        _ = withUnsafeMutablePointer(to: &usage) {
            $0.withMemoryRebound(to: rusage_info_t?.self, capacity: 1) {
                proc_pid_rusage(getpid(), RUSAGE_INFO_V6, $0)
            }
        }
        return usage.ri_instructions
    }
}

/// 760 processes: a third belong to other users, 20 are busy, 55 others
/// wake up for a moment each second, and 12 start and end each second.
private struct BusyMac {
    private var random = Generator(state: 42)
    private var second = 0
    private var averages: [Int32: Double] = [:]

    mutating func next() -> SamplerActor.Tick {
        second += 1
        var snapshot = Fixture.snapshot(second: second)
        snapshot.takenAtMs = Fixture.nowMs + UInt64(second) * 1000
        for i in 0..<250 { snapshot.processes.append(row(10_000 + Int32(i), "daemon\(i)", cpu: nil)) }
        for i in 0..<470 {
            let wakes = random.next(100) < 12
            snapshot.processes.append(row(20_000 + Int32(i), "helper\(i)", cpu: wakes ? Double(1 + random.next(8)) / 100 : 0))
        }
        for i in 0..<20 {
            let cpu = Double(60 / (i + 1) + random.next(9)) + Double(random.next(10)) / 10
            snapshot.processes.append(row(30_000 + Int32(i), "worker\(i)", cpu: cpu))
        }
        for i in 0..<12 {
            snapshot.processes.append(row(40_000 + Int32(second * 12 + i), "tool", parent: 30_003, cpu: Double(random.next(30))))
        }
        snapshot.processCount = UInt32(snapshot.processes.count)
        return SamplerActor.Tick(
            snapshot: snapshot, events: [], insights: nil, duration: .milliseconds(40), recording: nil, qosTimes: []
        )
    }

    private mutating func row(_ pid: Int32, _ name: String, parent: Int32 = 1, cpu: Double?) -> ProcessRow {
        let average = cpu.map { now in averages[pid].map { $0 + (now - $0) / 60 } ?? (pid < 30_000 ? 0.05 : now) }
        averages[pid] = average
        let bytes = UInt64(pid % 97 + 4) << 20
        return ProcessRow(
            pid: pid, ppid: parent, name: name, uid: cpu == nil ? 0 : 501, user: cpu == nil ? "root" : "alex",
            startTimeMs: cpu == nil ? nil : Fixture.nowMs, path: "/usr/local/bin/\(name)", status: .running,
            threads: cpu == nil ? nil : 4 + UInt32(random.next(2)), cpuPct: cpu, cpuAvgPct: average,
            topTierCpuPct: cpu.map { $0 / 2 }, cpuTimeNs: cpu.map { UInt64($0 * 1e9) + UInt64(second) * 1_000_000 },
            topTierTimeNs: 0, qos: cpu == nil ? nil : .utility,
            footprintBytes: cpu == nil ? nil : bytes + (cpu ?? 0 > 0 ? UInt64(random.next(40)) << 16 : 0),
            diskRead: 0, diskWritten: 0, diskReadPerS: cpu.map { $0 * 9000 }, diskWrittenPerS: 0,
            wakeups: 0, wakeupsPerS: cpu.map { $0 * 7 }, energyNj: 0, powerW: cpu.map { $0 * 0.02 },
            nice: 0, demoted: false, restricted: cpu == nil, failed: []
        )
    }

    /// The same numbers in every run.
    private struct Generator {
        var state: UInt64
        mutating func next(_ below: UInt64) -> Int {
            state = state &* 6_364_136_223_846_793_005 &+ 1_442_695_040_888_963_407
            return Int((state >> 33) % below)
        }
    }
}
