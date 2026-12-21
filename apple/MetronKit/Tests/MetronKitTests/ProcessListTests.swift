import Testing
@testable import MetronKit

/// kernel_task (0, its own parent) → launchd (1, restricted) → apps.
private let sample: [ProcessRow] = [
    row(0, parent: 0, "kernel_task", user: "root", cpu: nil),
    row(1, parent: 0, "launchd", user: "root", cpu: nil),
    row(100, parent: 1, "Finder", cpu: 0, avg: 0),
    row(200, parent: 1, "Xcode", cpu: 12, avg: 8),
    row(201, parent: 200, "swift-frontend", cpu: 90, avg: 40),
    row(202, parent: 200, "SourceKitService", cpu: 0, avg: 0.05),
    row(300, parent: 1, "zsh", cpu: 0, avg: 0.2),
    row(400, parent: 999, "orphan", cpu: 3), // parent not in the table
]

@Suite struct ProcessListTests {
    @Test func activeMeansCpuNowOrRecently() {
        #expect(isActive(row(1, cpu: 1, avg: 0.02)))
        #expect(!isActive(row(1, cpu: 0.9, avg: 0.02))) // an idle helper woke up
        #expect(isActive(row(1, cpu: 0, avg: 0.1)))
        #expect(!isActive(row(1, cpu: 0, avg: 0.09)))
        #expect(!isActive(row(1, cpu: nil))) // restricted: no evidence
        // Paused, it would leave the list before anyone could resume it.
        #expect(isActive(row(1, cpu: 0, avg: 0, status: .stopped)) && !isActive(row(1, cpu: nil, status: .stopped)))
    }

    @Test func filterMatchesNameUserOrPidPrefix() {
        let r = row(4321, "Safari", user: "alice")
        #expect(ProcessFilter("").matches(r))
        #expect(ProcessFilter("  ").matches(r))
        #expect(ProcessFilter("safa").matches(r))
        #expect(ProcessFilter("ALI").matches(r))
        #expect(ProcessFilter("43").matches(r))
        #expect(!ProcessFilter("21").matches(r)) // a PID matches by prefix only
        #expect(!ProcessFilter("chrome").matches(r))
    }

    @Test func treeFollowsParentsAndCutsCycles() {
        let a = arrange(sample, query: ProcessQuery(sort: .pid, ascending: true))
        #expect(a.roots == [0, 400]) // kernel_task's self-parent is cut; orphan is a root
        #expect(a.children(of: 0) == [1])
        #expect(a.children(of: 1) == [100, 200, 300])
        #expect(a.children(of: 200) == [201, 202])
        #expect(a.context.isEmpty)
        #expect(a.matchedCount == sample.count)
    }

    @Test func twoProcessCycleBecomesOneRoot() {
        let a = arrange([row(5, parent: 6), row(6, parent: 5)], query: ProcessQuery())
        #expect(a.roots.count == 1)
        #expect(a.matchedCount == 2)
    }

    @Test func activeTreeKeepsAncestorsAsContext() {
        let a = arrange(sample, query: ProcessQuery(scope: .active, sort: .pid, ascending: true))
        // Active: Xcode, swift-frontend, zsh, orphan. Restricted launchd and
        // kernel_task stay as context so the tree is intact.
        #expect(a.roots == [0, 400])
        #expect(a.children(of: 1) == [200, 300])
        #expect(a.children(of: 200) == [201])
        #expect(a.context == [0, 1])
        #expect(a.matchedCount == 4)
    }

    @Test func filteredTreeKeepsAncestorsAsContext() {
        let a = arrange(sample, query: ProcessQuery(filter: "swift"))
        #expect(a.roots == [0])
        #expect(a.children(of: 200) == [201])
        #expect(a.context == [0, 1, 200])
        #expect(a.matchedCount == 1)
    }

    /// 0.04 and 0.01 both show as 0.0, so neither goes first.
    @Test func cpuSortsByWhatIsShown() {
        let rows = [row(1, cpu: 0.01), row(2, cpu: 0.04), row(3, cpu: 0), row(4, cpu: 0.06)]
        #expect(arrange(rows, query: ProcessQuery(layout: .flat)).roots == [4, 1, 2, 3])
    }

    @Test func keepingTheOrderStillUpdatesTheFigures() {
        let query = ProcessQuery(layout: .flat)
        let old = arrange([row(1, cpu: 9), row(2, cpu: 5), row(3, "gone", cpu: 1)], query: query)
        let new = arrange([row(1, cpu: 2), row(2, cpu: 8), row(4, cpu: 50)], query: query)
        #expect(new.roots == [4, 2, 1])
        let kept = new.keepingOrder(of: old)
        #expect(kept.shape == old.shape) // 4 waits, 1 and 2 don't trade places
        #expect(kept.rows[1]?.cpuPct == 2 && kept.rows[2]?.cpuPct == 8)
        #expect(kept.rows[3]?.name == "gone" && kept.exited == [3])
        #expect(kept.rows[4] != nil && kept.matchedCount == 3) // it runs, it just isn't shown yet
    }

    @Test func flatListHasNoContext() {
        let a = arrange(sample, query: ProcessQuery(scope: .active, layout: .flat))
        #expect(a.roots == [201, 200, 400, 300]) // CPU % descending, ties by PID
        #expect(a.context.isEmpty)
        #expect(a.children(of: 200).isEmpty)
    }

    @Test func missingValuesSortLastInBothDirections() {
        let rows = [row(1, cpu: nil), row(2, cpu: 5), row(3, cpu: 50), row(4, cpu: nil), row(5, cpu: 5)]
        let down = arrange(rows, query: ProcessQuery(layout: .flat, sort: .cpu, ascending: false))
        #expect(down.roots == [3, 2, 5, 1, 4])
        let up = arrange(rows, query: ProcessQuery(layout: .flat, sort: .cpu, ascending: true))
        #expect(up.roots == [2, 5, 3, 1, 4])
    }

    @Test func namesSortCaseInsensitivelyAndNumerically() {
        let rows = [row(1, "b"), row(2, "A"), row(3, "item10"), row(4, "item9")]
        let a = arrange(rows, query: ProcessQuery(layout: .flat, sort: .name, ascending: true))
        #expect(a.roots == [2, 1, 4, 3])
    }

    @Test func notableStatusesSortFirstEitherWay() {
        let rows = [
            row(1), row(2, status: .zombie), row(3, status: .sleeping),
            row(4, status: .stopped), row(5, status: nil),
        ]
        let up = arrange(rows, query: ProcessQuery(layout: .flat, sort: .status, ascending: true))
        #expect(up.roots == [4, 2, 1, 3, 5])
        let down = arrange(rows, query: ProcessQuery(layout: .flat, sort: .status, ascending: false))
        #expect(down.roots == [2, 4, 1, 3, 5])
    }

    @Test func shapeIgnoresNumbersThatDontReorder() {
        let q = ProcessQuery(sort: .pid, ascending: true)
        var later = sample
        later[3] = row(200, parent: 1, "Xcode", cpu: 30, avg: 9)
        #expect(arrange(sample, query: q).shape == arrange(later, query: q).shape)
    }
}

@Suite struct ProcessFormatTests {
    @Test func cpuTimeMatchesTheCli() {
        #expect(ProcessFormat.cpuTime(1_230_000_000) == "0:01.23")
        #expect(ProcessFormat.cpuTime(61_500_000_000) == "1:01.50")
        #expect(ProcessFormat.cpuTime(3_725_000_000_000) == "1:02:05.00")
    }

    @Test func bytesUseBinaryUnits() {
        #expect(ProcessFormat.bytes(512) == "512 B")
        #expect(ProcessFormat.bytes(1536) == "1.5 KB")
        #expect(ProcessFormat.bytes(310 * 1024 * 1024 + 400 * 1024) == "310.4 MB")
        #expect(ProcessFormat.bytesPerSecond(0.2) == "0")
        #expect(ProcessFormat.bytesPerSecond(2048) == "2.0 KB/s")
    }

    @Test func powerSwitchesToWatts() {
        #expect(ProcessFormat.power(0.047) == "47 mW")
        #expect(ProcessFormat.power(1.234) == "1.23 W")
    }

    @Test func gridShowsOnlyStoppedAndZombie() {
        #expect(ProcessFormat.text(.status, row(1, status: .running)) == "")
        #expect(ProcessFormat.text(.status, row(1, status: .sleeping)) == "")
        #expect(ProcessFormat.text(.status, row(1, status: nil)) == "")
        #expect(ProcessFormat.text(.status, row(1, status: .stopped)) == "Paused")
        #expect(ProcessFormat.text(.status, row(1, status: .zombie)) == "Zombie")
        #expect(ProcessFormat.tooltip(.status, row(1, status: .running)) == nil)
        #expect(ProcessFormat.tooltip(.status, row(1, status: .zombie)) != nil)
        #expect(ProcessFormat.status(.idle) == "Starting")
        #expect(ProcessFormat.status(nil) == "—")
    }

    @Test func loadAndUptimeMatchTheCli() {
        let load = LoadAverage(one: 3.214, five: 2.9, fifteen: 2.55)
        #expect(ProcessFormat.loadAverage(load) == "3.21 2.90 2.55")
        #expect(ProcessFormat.uptime(ms: 0) == "0 m")
        #expect(ProcessFormat.uptime(ms: 4 * 60_000 + 59_000) == "4 m")
        #expect(ProcessFormat.uptime(ms: (3 * 60 + 12) * 60_000) == "3 h 12 m")
        #expect(ProcessFormat.uptime(ms: ((5 * 24 + 1) * 60 + 30) * 60_000) == "5 d 1 h")
    }

    @Test func restrictedRowsShowDashesAndExplainWhy() {
        var r = row(1, "launchd", user: "root", cpu: nil)
        r.failed = [FailedField(source: .rusage, errno: 1)]
        #expect(ProcessFormat.text(.cpu, r) == "—")
        #expect(ProcessFormat.text(.cpuTime, r) == "—")
        #expect(ProcessFormat.tooltip(.name, r)?.contains("resource usage (errno 1)") == true)
    }
}

@Suite struct PinningTests {
    @Test func flatPutsPinnedFirstInSortOrder() {
        let rows = [row(1, "a", cpu: 50), row(2, "cargo", cpu: 1), row(3, "cargo", cpu: 9), row(4, "b", cpu: 30)]
        let a = arrange(rows, query: ProcessQuery(layout: .flat, pinned: ["cargo"]))
        #expect(a.roots == [3, 2, 1, 4])
        #expect(a.pinned == [2, 3])
    }

    @Test func pinnedRowsIgnoreScopeAndFilter() {
        let rows = [row(1, "idle", cpu: 0, avg: 0), row(2, "busy", cpu: 5)]
        let active = arrange(rows, query: ProcessQuery(scope: .active, layout: .flat, pinned: ["idle"]))
        #expect(active.roots == [1, 2])
        let filtered = arrange(rows, query: ProcessQuery(layout: .flat, filter: "busy", pinned: ["idle"]))
        #expect(filtered.roots == [1, 2])
        #expect(filtered.matchedCount == 2)
    }

    @Test func treeLiftsPinnedRowWithItsSubtree() {
        // Xcode (200) is pinned: it leaves launchd and its children follow.
        let a = arrange(sample, query: ProcessQuery(sort: .pid, ascending: true, pinned: ["Xcode"]))
        #expect(a.roots == [200, 0, 400])
        #expect(a.children(of: 200) == [201, 202])
        #expect(a.children(of: 1) == [100, 300])
        #expect(a.pinned == [200])
    }

    @Test func pinnedRowInsideContextLeavesItBehind() {
        // Active scope: zsh (300) is active, Finder (100) is not but pinned.
        let a = arrange(sample, query: ProcessQuery(scope: .active, sort: .pid, ascending: true, pinned: ["Finder"]))
        #expect(a.roots == [100, 0, 400])
        #expect(a.children(of: 100).isEmpty)
        #expect(a.children(of: 1) == [200, 300]) // launchd stays as context for the rest
        #expect(a.context == [0, 1])
        #expect(!a.context.contains(100))
    }

    @Test func pinnedUnderPinnedStaysNested() {
        let rows = [row(1, "cargo", cpu: 1), row(2, parent: 1, "cargo", cpu: 2), row(3, parent: 2, "rustc", cpu: 3)]
        let a = arrange(rows, query: ProcessQuery(pinned: ["cargo"]))
        #expect(a.roots == [1])
        #expect(a.children(of: 1) == [2])
        #expect(a.children(of: 2) == [3])
    }

    @Test func unknownPinnedNameChangesNothing() {
        let plain = arrange(sample, query: ProcessQuery())
        let pinned = arrange(sample, query: ProcessQuery(pinned: ["nope"]))
        #expect(plain.shape == pinned.shape)
        #expect(pinned.pinned.isEmpty)
    }
}

@Suite struct TierAndQosTests {
    @Test func columnsNameTheTier() {
        #expect(ProcessColumn.topTier.title(topTier: "Super") == "Super %")
        #expect(ProcessColumn.topTier.title(topTier: nil) == "Fast tier")
        #expect(ProcessColumn.cpu.title(topTier: "Super") == "CPU %")
        #expect(ProcessColumn.topTier.help(topTier: "Super")?.contains("Super cores") == true)
    }

    @Test func cells() {
        #expect(ProcessFormat.text(.topTier, row(1, topTier: 12.34)) == "12.3")
        #expect(ProcessFormat.text(.topTier, row(1)) == "—")
        #expect(ProcessFormat.text(.qos, row(1, qos: .userInteractive)) == "Interactive")
        #expect(ProcessFormat.text(.qos, row(1)) == "—")
    }

    @Test func qosSortsByUrgencyWithUnknownLast() {
        let rows = [
            row(1, qos: .background), row(2), row(3, qos: .userInteractive), row(4, qos: .unspecified),
            row(5, qos: .utility),
        ]
        let q = ProcessQuery(layout: .flat, sort: .qos, ascending: true)
        #expect(arrange(rows, query: q).roots == [3, 5, 1, 4, 2])
    }

    @Test func topTierShareOfLifetime() {
        var r = row(1)
        #expect(ProcessFormat.topTierShare(r) == nil)
        r.cpuTimeNs = 200
        r.topTierTimeNs = 50
        #expect(ProcessFormat.topTierShare(r) == 0.25)
        r.cpuTimeNs = 0
        #expect(ProcessFormat.topTierShare(r) == nil)
    }
}

@Suite struct CpuPowerTests {
    private func power(_ w: Double?, _ source: CpuPowerSource = .measured, age: UInt64 = 0) -> PowerInfo {
        PowerInfo(
            cpuW: w, cpuSource: source, cpuAgeMs: age, gpuW: 0, aneW: 0, ramW: 0, chipW: 0, systemW: nil
        )
    }

    @Test func freshMeasurementNeedsNoNote() {
        #expect(ProcessFormat.cpuWatts(power(6.72)) == "6.7 W")
        #expect(ProcessFormat.cpuPowerNote(power(6.72, age: 2000)) == nil)
    }

    @Test func estimatesAndOldReadingsSaySo() {
        #expect(ProcessFormat.cpuWatts(power(12.3, .estimated)) == "≈12 W")
        #expect(ProcessFormat.cpuPowerNote(power(12.3, .estimated))?.contains("estimate") == true)
        #expect(ProcessFormat.cpuPowerNote(power(3, age: 12_000))?.contains("12 s old") == true)
        #expect(ProcessFormat.cpuWatts(power(nil)) == "—")
        #expect(ProcessFormat.cpuPowerNote(power(nil))?.contains("frozen") == true)
    }
}
