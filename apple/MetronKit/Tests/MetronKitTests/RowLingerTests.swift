import CoreGraphics
import Foundation
import Testing
@testable import MetronKit

@Suite struct RowLingerTests {
    @Test func firstSnapshotIsTheBaseline() {
        var l = RowLinger()
        l.ingest(snapshot(second: 1, [row(1), row(2)]))
        #expect(l.fresh.isEmpty)
        #expect(l.exited.isEmpty)
    }

    @Test func newRowsStayFreshForTwoSeconds() {
        var l = RowLinger()
        l.ingest(snapshot(second: 1, [row(1)]))
        let both = [row(1), row(2, start: 2000)]
        l.ingest(snapshot(second: 2, both))
        #expect(l.fresh == [2])
        l.ingest(snapshot(second: 3, both))
        #expect(l.fresh == [2])
        l.ingest(snapshot(second: 4, both))
        #expect(l.fresh.isEmpty)
    }

    @Test func exitedRowsStayForThreeSecondsWithTheirLastValues() {
        var l = RowLinger()
        l.ingest(snapshot(second: 1, [row(1), row(2, "gone", cpu: 42)]))
        for second in UInt64(2)...4 {
            l.ingest(snapshot(second: second, [row(1)]))
            #expect(l.exited.map(\.pid) == [2])
            #expect(l.exited.first?.cpuPct == 42)
        }
        l.ingest(snapshot(second: 5, [row(1)]))
        #expect(l.exited.isEmpty)
    }

    @Test func aReusedPidIsNewAndReplacesTheOldRow() {
        var l = RowLinger()
        l.ingest(snapshot(second: 1, [row(7, "old", start: 100)]))
        l.ingest(snapshot(second: 2, [row(7, "new", start: 1500)]))
        #expect(l.fresh == [7])
        #expect(l.exited.isEmpty)
    }

    @Test func aProcessThatExitsWhileFreshIsOnlyExited() {
        var l = RowLinger()
        l.ingest(snapshot(second: 1, [row(1)]))
        l.ingest(snapshot(second: 2, [row(1), row(2, start: 1500)]))
        l.ingest(snapshot(second: 3, [row(1)]))
        #expect(l.fresh.isEmpty)
        #expect(l.exited.map(\.pid) == [2])
    }

    @Test func restrictedRowsWithoutAStartTimeLingerToo() {
        var l = RowLinger()
        l.ingest(snapshot(second: 1, [row(1), row(2, cpu: nil)]))
        l.ingest(snapshot(second: 2, [row(1)]))
        #expect(l.exited.map(\.pid) == [2])
    }

    @Test func atMostTwentyStayLongestRunningFirst() {
        var l = RowLinger()
        // pid 100 started last, pid 129 first; one without a start time.
        let many = (0..<30).map { row(Int32(100 + $0), start: UInt64(10_000 - $0)) } + [row(50)]
        l.ingest(snapshot(second: 20, many))
        l.ingest(snapshot(second: 21, []))
        #expect(l.exited.map(\.pid) == (110...129).reversed().map(Int32.init))
    }
}

@Suite struct ExitedRowsTests {
    private let rows = [row(1, "launchd"), row(2, parent: 1, "shell", cpu: 5)]

    @Test func treeKeepsThemUnderTheirParentButDoesNotCountThem() {
        let a = arrange(rows, exited: [row(3, parent: 2, "make", cpu: 9)], query: ProcessQuery())
        #expect(a.roots == [1])
        #expect(a.children(of: 2) == [3])
        #expect(a.exited == [3])
        #expect(a.matchedCount == 2)
    }

    @Test func theyFollowFilterScopeAndSort() {
        let gone = [row(3, "make", cpu: 9), row(4, "idle", cpu: 0)]
        var q = ProcessQuery(scope: .active, layout: .flat)
        var a = arrange(rows, exited: gone, query: q)
        #expect(a.roots == [3, 2])
        #expect(a.matchedCount == 1)
        q.filter = "shell"
        a = arrange(rows, exited: gone, query: q)
        #expect(a.roots == [2])
        #expect(a.matchedCount == 1)
    }

    @Test func pinnedOnesStayOnTop() {
        let q = ProcessQuery(layout: .flat, filter: "zzz", pinned: ["make"])
        let a = arrange(rows, exited: [row(3, "make", cpu: 9)], query: q)
        #expect(a.roots == [3])
        #expect(a.pinned == [3])
        #expect(a.matchedCount == 0)
    }

    @Test func aRunningProcessWithTheSamePidWins() {
        let a = arrange(rows, exited: [row(2, "ghost")], query: ProcessQuery())
        #expect(a.rows[2]?.name == "shell")
        #expect(a.exited.isEmpty)
    }

    /// An exited parent outside the filter is context, and still marked.
    @Test func anExitedAncestorIsContext() {
        let gone = [row(3, parent: 1, "outer"), row(4, parent: 3, "match")]
        let a = arrange(rows, exited: gone, query: ProcessQuery(filter: "match"))
        #expect(a.children(of: 3) == [4])
        #expect(a.context == [1, 3])
        #expect(a.exited == [3, 4])
        #expect(a.matchedCount == 0)
    }
}

@Suite struct SparklineTests {
    private func at(_ s: Double) -> Date { Date(timeIntervalSince1970: s) }

    @Test func mapsTimeAndValueIntoTheBox() {
        let points = SparklineShape.points(
            [(at(30), 5), (at(40), 0), (at(70), 50), (at(100), 200)],
            end: at(100), window: 60, top: 100, size: CGSize(width: 60, height: 10)
        )
        // The value from 70 s ago is out; one above the top is clamped.
        #expect(points == [CGPoint(x: 0, y: 0), CGPoint(x: 30, y: 5), CGPoint(x: 60, y: 10)])
    }

    @Test func anEmptyBoxOrScaleDrawsNothing() {
        let v = [(time: at(1), value: 1.0)]
        #expect(SparklineShape.points(v, end: at(1), window: 60, top: 0, size: CGSize(width: 9, height: 9)).isEmpty)
        #expect(SparklineShape.points(v, end: at(1), window: 60, top: 1, size: .zero).isEmpty)
    }

    @Test func theScaleIsThePeakWithAFloor() {
        let p = { ProcessPoint(time: .now, cpuPct: $0) }
        #expect(SparklineShape.cpuTop([]) == 10)
        #expect(SparklineShape.cpuTop([p(1), p(3)]) == 10)
        #expect(SparklineShape.cpuTop([p(1), p(240)]) == 240)
    }

    @Test func theSparklineColumnIsNotSortable() {
        #expect(!ProcessColumn.history.isSortable)
        #expect(ProcessColumn.allCases.filter { !$0.isSortable } == [.history])
    }
}

@Suite struct DecodingTests {
    /// Names of every length shift the numbers after them to every offset
    /// (see scripts/patch-bindings.py).
    @Test func numbersSurviveAnyAlignment() throws {
        let rows = (0..<17).map { n in
            var r = row(
                Int32(n) - 8, parent: .min, String(repeating: "é", count: n / 2) + (n % 2 == 1 ? "x" : ""),
                cpu: 12.345 * Double(n), start: .max - UInt64(n), qos: .utility
            )
            r.footprintBytes = 0x0102_0304_0506_0708
            r.failed = [FailedField(source: .rusage, errno: -1)]
            return r
        }
        let s = snapshot(second: 1_766_000_000, rows)
        #expect(try FfiConverterTypeSnapshot_lift(FfiConverterTypeSnapshot_lower(s)) == s)
    }
}
