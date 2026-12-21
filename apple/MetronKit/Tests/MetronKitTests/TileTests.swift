import Foundation
import Testing
@testable import MetronKit

/// Who is busiest, and what the tiles say.
@Suite struct BusiestTests {
    @Test func namesAddUp() {
        let rows = [
            row(1, "rustc", cpu: 90), row(2, "rustc", cpu: 98), row(3, "ld", cpu: 120),
            row(4, "idle", cpu: 0), row(5, "root", cpu: nil), row(6, "b", cpu: 5), row(7, "a", cpu: 5),
        ]
        let busiest = busiestNames(rows, limit: 3)
        #expect(busiest.map(\.name) == ["rustc", "ld", "a"]) // equal ones by name
        #expect(busiest[0] == BusyName(name: "rustc", count: 2, cpuPct: 188, pid: 2))
        #expect(busiest[0].load == "1.9 cores" && busiest[2].load == "5%")
        #expect(busiestNames(rows, limit: 99).count == 4 && busiestNames([], limit: 3).isEmpty)
    }

    @Test func appsAddUp() {
        var s = snapshot(second: 1, [
            row(10, "Safari", cpu: 5, app: 7), row(11, "Helper", cpu: 30, app: 7),
            row(20, "make", cpu: 20, path: "/usr/bin/make"), row(21, "lost", cpu: 1, app: 99),
        ])
        s.apps = [AppInfo(id: 7, name: "Safari", path: "/Applications/Safari.app")]
        let apps = busiestApps(s, limit: 5)
        #expect(apps.map(\.name) == ["Safari", "make", "lost"])
        #expect(apps[0].cpuPct == 35 && apps[0].count == 2 && apps[0].pid == 11 && apps[0].rowId == s.apps[0].rowId)
        #expect(apps[1].rowId == 20 && apps[1].path == "/usr/bin/make")
    }

    @Test func historyKeepsWhoWasBusy() {
        var h = SystemHistory()
        h.append(snapshot(second: 10, [row(1, "a", cpu: 9)]), pinned: [])
        h.append(snapshot(second: 11, [row(2, "b", cpu: 9)]), pinned: [])
        h.append(snapshot(second: 40, [row(3, "c", cpu: 9)]), pinned: [])
        func name(_ t: Double) -> String? { h.point(near: Date(timeIntervalSince1970: t))?.busiest.first?.name }
        #expect(name(10.4) == "a" && name(10.6) == "b" && name(43) == "c")
        #expect(name(25) == nil) // nothing sampled around then
        #expect(SystemHistory().point(near: .now) == nil)
    }
}

@Suite struct TileTests {
    @Test func sharesPerTile() {
        var r = row(1, cpu: 50, topTier: 30, memory: 2 << 30, gpu: 12)
        (r.netInPerS, r.netOutPerS, r.diskReadPerS, r.diskWrittenPerS, r.powerW) = (1000, 24, 2048, 0, 1.5)
        var s = snapshot(second: 1, [r])
        s.clusters = [(0, 1), (2, 0)].map { id, tier in
            ClusterSample(clusterId: id, tier: tier, logicalIds: [], loadPct: 0, freqMhz: nil, activePct: nil, capacityPct: nil)
        }
        func text(_ tile: Tile) -> String? { tile.share(of: r, in: s).map(tile.text) }
        #expect(text(.cluster(2)) == "30.0%" && text(.cluster(0)) == "20.0%")
        #expect(text(.gpu) == "12.0%" && text(.memory) == "2.0 GB" && text(.network) == "1.0 KB/s")
        #expect(text(.disk) == "2.0 KB/s" && text(.power) == "1.50 W")
        s.tiers.removeLast() // no split known
        #expect(text(.cluster(2)) == "50.0%")
        #expect(Tile.gpu.needs.processGpu && !Tile.gpu.needs.processNetwork && Tile.memory.needs == .none)
        #expect(topProcesses([r, row(2, "none"), row(3, cpu: nil)], limit: 5, by: \.cpuPct).map(\.row.pid) == [1])
    }

    @Test func driveHealthInOneSentence() {
        var health = DriveHealth(warning: false, tempC: 52, usedPct: 0, sparePct: 100, writtenBytes: 18_240_000_000_000, mediaErrors: 0)
        func text() -> String { DriveInfo(name: "SSD", internal: true, health: health).summary }
        #expect(text() == "Healthy · 0% of rated life used · 18.2\u{A0}TB written")
        (health.warning, health.usedPct, health.writtenBytes) = (true, 104, 480_000_000_000)
        #expect(text() == "The drive reports a problem · 104% of rated life used · 480\u{A0}GB written")
        #expect(DriveInfo(name: "USB", internal: false, health: nil).summary == "Not reported by this drive")
    }

    @Test func batteryInOneSentence() {
        func battery(_ state: BatteryState, plugged: Bool, charge: Double = 60, watts: Double? = nil, minutes: UInt32? = nil) -> BatteryInfo {
            BatteryInfo(chargePct: charge, state: state, pluggedIn: plugged, powerW: watts, minutesLeft: minutes,
                        cycles: nil, tempC: nil, maxCapacityPct: nil)
        }
        #expect(battery(.charging, plugged: true, minutes: 35).timeLeft == "35 m until full")
        #expect(battery(.discharging, plugged: false, minutes: 161).timeLeft == "2 h 41 m left")
        #expect(battery(.idle, plugged: true, minutes: 9).timeLeft == nil)
        #expect(battery(.discharging, plugged: true, watts: -5).summary == "Plugged in, but using 5.0 W from the battery")
        #expect(battery(.discharging, plugged: true).summary == "Plugged in, but using the battery")
        #expect(battery(.discharging, plugged: false).summary == "On battery")
        #expect(battery(.idle, plugged: true).summary == "Plugged in, not charging")
        #expect(battery(.idle, plugged: true, charge: 100).summary == "Full")
        #expect(battery(.discharging, plugged: false, charge: 9).isLow && !battery(.charging, plugged: true, charge: 9).isLow)
    }

    @Test func shortRates() {
        #expect([0, 300, 40_000, 1_022_976, 1_500_000, 12_000_000, 3e9].map(ProcessFormat.rate)
            == ["0 KB/s", "0 KB/s", "39 KB/s", "999 KB/s", "1.4 MB/s", "11 MB/s", "2.8 GB/s"])
    }

    @Test func littleDoesNotFillAGraph() {
        #expect(SparklineShape.top(peak: 0.1, least: 5) == 5 && SparklineShape.top(peak: 100, least: 5) == 105)
    }

    @Test func commandLinesCanBePastedBack() {
        #expect(ProcessFormat.commandLine(["python3", "train.py", "--rate=0.1"]) == "python3 train.py --rate=0.1")
        #expect(ProcessFormat.commandLine(["sh", "-c", "echo $HOME", "", "it's"]) == #"sh -c 'echo $HOME' '' 'it'\''s'"#)
        #expect(ProcessFormat.commandLine([]) == "")
    }
}
