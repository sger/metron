import Foundation
import Testing
@testable import MetronKit

@Suite struct HistoryTests {
    @Test func ringKeepsTheNewestOldestFirst() {
        var ring = RingBuffer<Int>(capacity: 3)
        #expect(ring.isEmpty)
        ring.append(1)
        ring.append(2)
        #expect(Array(ring) == [1, 2])
        for i in 3...7 { ring.append(i) }
        #expect(Array(ring) == [5, 6, 7])
        #expect(ring.count == 3)
        #expect(ring.first == 5 && ring.last == 7)
        #expect(Array(ring.suffix(2)) == [6, 7])
    }

    @Test func systemHistoryRecordsFiguresAndPinnedSums() {
        var h = SystemHistory()
        let procs = [
            row(1, "cargo", cpu: 50), row(2, "cargo", cpu: 30), row(3, "rustc", cpu: 90),
            row(4, "cargo", cpu: nil), // restricted: adds nothing
            row(5, "rootd", cpu: nil), // only restricted: no value, not 0
        ]
        h.append(snapshot(second: 10, procs, cpu: 42, tierLoad: [70, 15]), pinned: ["cargo", "absent", "rootd"])
        h.append(snapshot(second: 11, [], chipW: nil, pressure: nil), pinned: ["cargo"])

        #expect(h.tierNames == ["Super", "Performance"])
        #expect(h.points.count == 2)
        let p = h.points[0]
        #expect(p.time == Date(timeIntervalSince1970: 10))
        #expect(p.cpuPct == 42)
        #expect(p.tierLoadPct == [70, 15])
        #expect(p.memoryPressurePct == 40)
        #expect(p.chipW == 3)
        #expect(p.pinnedCpuPct == ["cargo": 80]) // no "absent" or "rootd" key: a gap
        let q = h.points[1]
        #expect(q.chipW == nil && q.memoryPressurePct == nil)
        #expect(q.pinnedCpuPct.isEmpty)
    }

    @Test func systemHistoryHoldsFiveMinutes() {
        var h = SystemHistory()
        for s in 0..<UInt64(SystemHistory.capacity + 10) {
            h.append(snapshot(second: s, []), pinned: [])
        }
        #expect(h.points.count == 300)
        #expect(h.points.first?.time == Date(timeIntervalSince1970: 10))
    }

    /// At a tick every two seconds, as with only the menu-bar item.
    @Test func systemHistoryHoldsFiveMinutesOfSlowTicks() {
        var h = SystemHistory()
        for s in 0..<UInt64(400) { h.append(snapshot(second: s * 2, []), pinned: []) }
        #expect(h.points.count == 151)
        #expect(h.points.first?.time == Date(timeIntervalSince1970: 498))
        // After a pause nothing old is left.
        h.append(snapshot(second: 5000, []), pinned: [])
        #expect(h.points.count == 1)
    }

    @Test func processHistoryPrunesExitsAndResetsReusedPids() {
        var h = ProcessHistory()
        let a = row(7, "a", cpu: 10, start: 100)
        h.append(snapshot(second: 1, [a, row(8, "b", cpu: 5, start: 100), row(9, cpu: nil)]))
        h.append(snapshot(second: 2, [row(7, "a", cpu: 20, start: 100), row(8, "b", cpu: 6, start: 100)]))
        let key = ProcessKey(a)
        #expect(h.points(for: key).map(\.cpuPct) == [10, 20])
        #expect(h.points(for: key).map(\.time) == [Date(timeIntervalSince1970: 1), Date(timeIntervalSince1970: 2)])
        #expect(h.points(for: ProcessKey(pid: 9, startTimeMs: nil)).isEmpty) // restricted
        #expect(h.count == 2)

        // pid 8 exits; pid 7 is reused by a new process.
        h.append(snapshot(second: 3, [row(7, "a2", cpu: 1, start: 2500)]))
        #expect(h.count == 1)
        #expect(h.points(for: key).isEmpty)
        #expect(h.points(for: ProcessKey(pid: 7, startTimeMs: 2500)).map(\.cpuPct) == [1])
    }

    /// The line of a closed row: a process that started later adds to the
    /// newest points only, and one without figures adds nothing.
    @Test func severalHistoriesAddUp() {
        var h = ProcessHistory()
        let (old, young) = (row(1, cpu: 10, start: 0), row(2, cpu: 5, start: 2000))
        for s in 1...2 as ClosedRange<UInt64> { h.append(snapshot(second: s, [old])) }
        h.append(snapshot(second: 3, [old, young]))
        let keys = [young, old, row(3, cpu: nil)].map(ProcessKey.init)
        #expect(h.points(for: keys).map(\.cpuPct) == [10, 10, 15])
        #expect(h.points(for: keys).map(\.time.timeIntervalSince1970) == [1, 2, 3])
        #expect(h.points(for: [keys[0]]).map(\.cpuPct) == [5])
        #expect(h.points(for: [keys[2], keys[2]]).isEmpty && h.points(for: [ProcessKey]()).isEmpty)
    }

    /// Points come every three seconds while the window is hidden.
    @Test func sixtySecondsAreCountedByTheClock() {
        var h = ProcessHistory()
        for s in stride(from: UInt64(0), through: 120, by: 3) {
            h.append(snapshot(second: s, [row(1, cpu: 1, start: 0), row(2, cpu: 2, start: 0)]))
        }
        let keys = [1, 2].map { ProcessKey(pid: $0, startTimeMs: 0) }
        for points in [h.points(for: keys[0]), h.points(for: keys)] {
            #expect(points.first?.time == Date(timeIntervalSince1970: 60))
            #expect(points.last?.time == Date(timeIntervalSince1970: 120))
            #expect(points.count == 21)
        }
        #expect(h.points(for: keys).allSatisfy { $0.cpuPct == 3 })
    }

    @Test func processHistoryHoldsSixtySeconds() {
        var h = ProcessHistory()
        for s in 0..<UInt64(100) {
            h.append(snapshot(second: s, [row(1, cpu: Double(s), start: 0)]))
        }
        let points = h.points(for: ProcessKey(pid: 1, startTimeMs: 0))
        #expect(points.count == 60)
        #expect(points.first?.cpuPct == 40)
    }
}
